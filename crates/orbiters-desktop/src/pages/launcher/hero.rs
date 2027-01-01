//! The top of Home: the two Play buttons, always there (REQUEST15 7a), with the VRChat profile they start on under
//! them (each profile its own account; one VRChat per profile, several side by side on a PC, one at a time on a Mac), then
//! a received invite's card with both Play buttons in it.

use super::states::{self, PlayState};
use super::{access_name, cover_uv, region_tag, Cx, State};
use egui::{pos2, vec2, Align2, CursorIcon, Id, Rect, Sense, Ui};
use orbiters_core::launcher::{Action, EngineSetup, Game, GameProfile, Invite, InviteKind, JoinFailure, JoinStep, Joining, LaunchMode};
use orbiters_core::vrchat_launch::{SEVERAL_HERE, VR_HERE};
use orbiters_i18n::tr;
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::icons;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::{paint, widgets};

const PLAY_H: f32 = 84.0;
/// The Steam sign-in's card on a Mac: its QR code and what to do with it.
const SIGN_IN_H: f32 = 196.0;
/// The profile choice under the Play buttons: its chips' height, the room above it.
const CHIP_H: f32 = 32.0;
const CHIP_GAP: f32 = 8.0;
const CHOICE_TOP: f32 = 12.0;
const INVITE_H: f32 = 188.0;
const LINE_H: f32 = 52.0;

/// The invite to show: the newest one not put away; none of a list whose account is gone.
fn invite(state: &State) -> Option<Invite> {
    if state.stale() {
        return None;
    }
    state.data.invites.iter().find(|i| i.kind == InviteKind::Invite && !state.dismissed.contains(&i.id)).cloned()
}

/// Home's Play part as block `index`; nothing while there is nothing to play. The Play buttons stay whatever runs, with the
/// profile choice; an invite's card follows them, then, on a Mac, what there is to say of its engine.
pub fn hero(ui: &mut Ui, cx: &mut Cx, state: &mut State, index: usize) {
    hero_of(ui, cx, state, index, &mut false);
}

/// The same with the question to link the VRChat account right under the Play buttons, over the rows of their choices: in the smallest
/// window those end at its foot, and the question under them was out of sight (batch 1332). Without the buttons it comes last.
pub fn hero_asking(ui: &mut Ui, cx: &mut Cx, state: &mut State, index: usize) {
    let mut asks = true;
    hero_of(ui, cx, state, index, &mut asks);
    if asks {
        super::super::vrchat_link_card::card(ui, cx, index + 1);
    }
}

/// `asks`: the question is still to be drawn.
fn hero_of(ui: &mut Ui, cx: &mut Cx, state: &mut State, index: usize, asks: &mut bool) {
    if !VR_HERE {
        super::mac_vr::turn(ui, cx, state);
    }
    if !state.shown() {
        return;
    }
    let (play, mut index) = hero_profiles(ui, cx, state, index, asks);
    // A private place on its way to the VRChat started without it, or why it was not delivered: nothing of another account's.
    if let Some(on_its_way) = state.data.joining.clone().filter(|_| !state.stale()) {
        super::super::block(ui, cx, index, LINE_H, |ui, rect| joining(ui, cx, state, rect, &on_its_way));
        index += 1;
    }
    // A start Easy Anti-Cheat holds or stopped: what happened, and what comes next (batch 1260).
    // It may be under the end of the window: brought into view when it comes and when what it says turns.
    let seen = Id::unique("launcher-held-seen");
    if let Some(held) = state.data.start_held.clone() {
        let h = held_layout(ui, &held).height;
        let says = (held.why.as_ref().map(|w| w.kind), held.starts_at.is_some());
        let now = anim::time(ui.ctx());
        let mut was = ui.data(|d| d.get_temp::<HeldSeen>(seen)).filter(|w| w.says == says).unwrap_or(HeldSeen { says, since: now, left: false });
        // Whoever scrolls goes where they want.
        was.left |= ui.input(|i| i.smooth_scroll_delta != egui::Vec2::ZERO);
        ui.data_mut(|d| d.insert_temp(seen, was));
        let since = now - was.since;
        if since < HELD_AFTER {
            // Home stays at its top for its first moments: asked for then, it would be lost.
            ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(HELD_AFTER - since));
        } else if since < HELD_FOR && !was.left {
            // Kept there while what is above it still comes in. (Out of the block: one that is out of sight is not drawn, and would never ask.)
            let rect = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), h)).expand2(vec2(0.0, 16.0));
            let still = cx.snap.settings.reduce_motion || crate::appearance::system_reduces_motion();
            if rect.bottom() > ui.clip_rect().bottom() || rect.top() < ui.clip_rect().top() {
                ui.scroll_to_rect_animation(rect, None, egui::style::ScrollAnimation::duration(if still { 0.0 } else { 0.35 }));
            }
        }
        super::super::block(ui, cx, index, h, |ui, rect| start_held(ui, cx, state, rect, &held));
        index += 1;
    } else {
        ui.data_mut(|d| d.remove::<HeldSeen>(seen));
    }
    if VR_HERE {
        return;
    }
    let running = matches!(state.data.game, Game::Running(_));
    if !VR_HERE && matches!(play, PlayState::Ready | PlayState::Starting(_)) && matches!(state.data.engine_setup, Some(EngineSetup::Downloading { .. } | EngineSetup::Installing)) {
        return mac_setup(ui, cx, state, index, state.chosen_profile.unwrap_or_default());
    }
    // A Mac whose engine has a record it cannot read: said under the Play button, with what can be done.
    if let Some(trouble) = state.data.start_trouble.clone() {
        return super::super::block(ui, cx, index, LINE_H, |ui, rect| start_trouble(ui, cx, state, rect, &trouble));
    }
    // A Mac whose VRChat (Home's own) lost its graphics for good: said under the Play button, with a restart (of that very
    // game, on its own profile, whichever one is chosen).
    if let Some(session) = state.data.picture_lost.clone().filter(|_| running) {
        return super::super::block(ui, cx, index, LINE_H, |ui, rect| picture_lost(ui, cx, state, rect, &session));
    }
    // A VRChat in the headset: where that is.
    if super::mac_vr::line(ui, cx, state, index) {
        return;
    }
    // A Mac whose engine's files no game starts on: said under the Play button, with what ends it.
    if let Some(trouble) = state.data.engine_trouble.clone().filter(|_| !running) {
        if trouble.repairing && matches!(play, PlayState::Starting(_)) {
            return;
        }
        return super::super::block(ui, cx, index, LINE_H, |ui, rect| engine_trouble(ui, cx, state, rect, &trouble));
    }
    // A Mac that does not let N4N0 see VRChat's window: nothing of ours can show round its menus, and only Settings said why.
    #[cfg(target_os = "macos")]
    if matches!(play, PlayState::Ready | PlayState::Starting(_) | PlayState::Running(_)) && (cx.snap.settings.orbit.any() || crate::panels_wanted::desk_translate_reads(&cx.snap.settings.translate)) {
        if let (_, Some(needs @ crate::state::OrbitNeeds::ScreenRecording)) = super::super::settings::orbit_now(cx.snap) {
            return super::super::block(ui, cx, index, LINE_H, |ui, rect| screen_recording(ui, cx, rect, needs));
        }
    }
    // A Mac about to start VRChat in Low Power Mode while on power: said, with where to change it (never changed here).
    #[cfg(target_os = "macos")]
    if matches!(play, PlayState::Ready | PlayState::Starting(_)) && crate::mac_display::low_power_on_power() {
        return super::super::block(ui, cx, index, LINE_H, low_power);
    }
    let _ = play;
}

/// VRChat's own words when it could not find an instance as a link named it (its log's "Failed creating world instance …").
const BAD_RESPONSE: &str = "Bad response data"; // i18n: not shown (VRChat's own words, matched)

/// The line of a private place on its way ([`Joining`]).
pub(crate) fn joining_line(joining: &Joining) -> String {
    let name = if joining.world.trim().is_empty() { tr("A world").to_string() } else { joining.world.clone() };
    match &joining.step {
        JoinStep::Starting => tr!("Starting VRChat, then joining {name}…", name = name),
        JoinStep::SigningIn => tr!("VRChat is up: joining {name} once it says who is signed in…", name = name),
        JoinStep::Failed(JoinFailure::OtherAccount) => tr!("{name} was not joined: VRChat is signed in as another account.", name = name),
        JoinStep::Failed(JoinFailure::NoProof) => tr!("{name} was not joined: VRChat did not say in time who is signed in.", name = name),
        JoinStep::Failed(JoinFailure::Gone) => tr!("{name} was not joined: VRChat did not start, or closed too soon.", name = name),
        JoinStep::Failed(JoinFailure::Elsewhere) => tr!("{name} was not joined: another VRChat start came in its place.", name = name),
        JoinStep::Failed(JoinFailure::Log(trouble)) => tr!("{name} was not joined: {reason}", name = name, reason = super::destinations::log_words(trouble)),
        JoinStep::Failed(JoinFailure::NotSent(words)) => tr!("{name} was not joined: {reason}", name = name, reason = words),
        JoinStep::Entering => tr!("VRChat is opening its first world: joining {name} as soon as it is in…", name = name),
        JoinStep::Arriving => tr!("Joining {name}…", name = name),
        JoinStep::PressJoin => tr!("VRChat opened {name}'s page: press Join there.", name = name),
        JoinStep::AcceptInvite => tr!("Invite to {name} sent to you: accept it in VRChat's notifications.", name = name),
        JoinStep::Failed(JoinFailure::InviteNotAccepted) => tr!("The invite to {name} was not accepted in VRChat. Send it again?", name = name),
        JoinStep::Failed(JoinFailure::WentElsewhere(other)) => tr!("{name} was not joined: VRChat went to {other} instead.", name = name, other = other),
        JoinStep::Failed(JoinFailure::Ignored) => tr!("{name} was not joined: VRChat ignored it while it was loading a world. Press Try again.", name = name),
        // VRChat's "Bad response data": it could not find the instance as named (2026-12-02).
        JoinStep::Failed(JoinFailure::Refused(words)) if words.contains(BAD_RESPONSE) => tr!("{name} was not joined: VRChat could not find this instance. Press Try again.", name = name),
        JoinStep::Failed(JoinFailure::Refused(words)) => tr!("{name} was not joined: VRChat could not open this instance ({reason}). It may have closed, be full or need an invite.", name = name, reason = words),
        JoinStep::Failed(JoinFailure::NotArrived) => tr!("{name} was not joined: VRChat did not go there. The instance may have closed or be full, or VRChat may be asking you to confirm.", name = name),
    }
}

/// A private place VRChat was started without: on its way, or why it was not delivered, with another try; × gives it up.
fn joining(ui: &mut Ui, cx: &Cx, state: &mut State, rect: Rect, joining: &Joining) {
    let failed = matches!(joining.step, JoinStep::Failed(_));
    let line = joining_line(joining);
    let close = Rect::from_center_size(pos2(rect.right() - 26.0, rect.center().y), vec2(30.0, 30.0));
    // Whose the VRChat is cannot be told: the account's own invite is what is left.
    let again = match &joining.step {
        JoinStep::Failed(why) if why.unproven() => tr("Invite me"),
        JoinStep::Failed(JoinFailure::InviteNotAccepted) => tr("Send it again"),
        _ => tr("Try again"),
    };
    let button = failed.then(|| widgets::Button::new(again).variant(widgets::Variant::Primary).id_salt("launcher-join-again"));
    let bw = button.as_ref().map_or(0.0, |b| b.desired_width(ui));
    let at = Rect::from_min_size(pos2(close.left() - 8.0 - bw, rect.center().y - 16.0), vec2(bw, 32.0));
    let p = ui.painter().clone();
    widgets::frame(&p, rect, 16.0, theme::surface_soft());
    if failed {
        widgets::icon(&p, pos2(rect.left() + 26.0, rect.center().y), icons::WARNING_CIRCLE, 17.0, theme::WARN);
    } else {
        orbiters_ui::feedback::spinner(&p, pos2(rect.left() + 26.0, rect.center().y), 8.0, 2.0, theme::accent());
    }
    let text = Rect::from_min_max(pos2(rect.left() + 46.0, rect.top()), pos2(at.left() - 12.0, rect.bottom()));
    widgets::text_truncated(&p, pos2(text.left(), rect.center().y), Align2::LEFT_CENTER, &Txt::new(line.clone(), 13.0).color(theme::fg_2()), text.width());
    ui.interact(text, Id::unique("launcher-joining"), Sense::hover()).on_hover_text(line);
    let clock = anim::time(ui.ctx());
    if button.is_some_and(|b| b.show_at(ui, at).clicked()) {
        state.act(cx, clock, Action::JoinAgain);
    }
    if widgets::activated(&widgets::IconButton::new(icons::X, orbiters_i18n::mark("Dismiss")).size(30.0, 14.0).id_salt("launcher-joining-x").show_at(ui, close)) {
        state.act(cx, clock, Action::ForgetJoining);
    }
}

/// Home's VRChat runs and its graphics went for good (confirmed: R1 of the performance review): a line and a restart,
/// which quits that very session, the one shown here, and starts it again through the one start (checked again on the
/// click).
fn picture_lost(ui: &mut Ui, cx: &Cx, state: &mut State, rect: Rect, session: &str) {
    let button = widgets::Button::new(tr("Restart VRChat")).variant(widgets::Variant::Primary).id_salt("launcher-restart-lost");
    let bw = button.desired_width(ui);
    let at = Rect::from_min_size(pos2(rect.right() - 12.0 - bw, rect.center().y - 16.0), vec2(bw, 32.0));
    let p = ui.painter().clone();
    widgets::frame(&p, rect, 16.0, theme::surface_soft());
    widgets::icon(&p, pos2(rect.left() + 26.0, rect.center().y), icons::WARNING_CIRCLE, 17.0, theme::WARN);
    let line = tr("VRChat's picture stopped on this Mac and will not come back: restart it.");
    widgets::text_truncated(&p, pos2(rect.left() + 46.0, rect.center().y), Align2::LEFT_CENTER, &Txt::new(line, 13.0).color(theme::fg_2()), at.left() - rect.left() - 58.0);
    let clicked = button.show_at(ui, at).on_hover_text(tr("Asks VRChat to quit, as its own Quit does, then starts it again as Home started it.")).clicked();
    if clicked {
        state.act(cx, anim::time(ui.ctx()), Action::RestartLostGame { session: session.to_owned() });
    }
}

/// The files of the Mac's engine no game starts on: what ends it, the files on hover, and Repair when that is what does
/// (it installs them again; while it does, how far it is).
fn engine_line(trouble: &orbiters_core::launcher::EngineTrouble) -> String {
    use orbiters_core::obelisk::EngineAction;
    match (trouble.repairing, trouble.percent, trouble.action) {
        (true, Some(percent), _) => tr!("Repairing what runs VRChat: {percent} %", percent = percent),
        (true, None, _) => tr("Repairing what runs VRChat…").into(),
        (false, _, EngineAction::QuitGame) => tr("An update of what runs VRChat was cut short while a game runs on it: quit that game, then press Play.").into(),
        (false, _, EngineAction::CheckStorage) => tr("What runs VRChat on this Mac cannot be locked while it plays: check that its folder can be written and that its disk is not full.").into(),
        (false, _, _) => tr("What runs VRChat on this Mac is not whole, so it was not started.").into(),
    }
}

fn engine_trouble(ui: &mut Ui, cx: &Cx, state: &mut State, rect: Rect, trouble: &orbiters_core::launcher::EngineTrouble) {
    let repairs = trouble.action == orbiters_core::obelisk::EngineAction::Repair;
    let line = engine_line(trouble);
    let button = (repairs && !trouble.repairing).then(|| widgets::Button::new(tr("Repair")).variant(widgets::Variant::Primary).id_salt("launcher-repair-engine"));
    let bw = button.as_ref().map_or(0.0, |b| b.desired_width(ui));
    let at = Rect::from_min_size(pos2(rect.right() - 12.0 - bw, rect.center().y - 16.0), vec2(bw, 32.0));
    let p = ui.painter().clone();
    widgets::frame(&p, rect, 16.0, theme::surface_soft());
    widgets::icon(&p, pos2(rect.left() + 26.0, rect.center().y), if trouble.repairing { icons::INFO } else { icons::WARNING_CIRCLE }, 17.0, if trouble.repairing { theme::fg_3() } else { theme::WARN });
    let text = Rect::from_min_max(pos2(rect.left() + 46.0, rect.top()), pos2(at.left() - 12.0, rect.bottom()));
    widgets::text_truncated(&p, pos2(text.left(), rect.center().y), Align2::LEFT_CENTER, &Txt::new(line.clone(), 13.0).color(theme::fg_2()), text.width());
    let told = if trouble.paths.is_empty() { line } else { trouble.paths.join("\n") };
    ui.interact(text, Id::unique("launcher-engine-files"), Sense::hover()).on_hover_text(told);
    if let Some(button) = button {
        let clicked = button.show_at(ui, at).on_hover_text(tr("Downloads what runs VRChat again and puts it in place once it is whole: your games, sign-in and settings stay.")).clicked();
        if clicked {
            state.act(cx, anim::time(ui.ctx()), Action::RepairEngine);
        }
    }
}

/// The card of a start that waits or failed: its texts laid out, and how high it is.
struct HeldLayout {
    title: std::sync::Arc<egui::Galley>,
    line: std::sync::Arc<egui::Galley>,
    buttons: Vec<(widgets::Button<'static>, f32, Action)>,
    height: f32,
}

const HELD_PAD: f32 = 14.0;

/// What the card said when it was last brought into view.
#[derive(Clone, Copy)]
struct HeldSeen {
    says: (Option<orbiters_core::anticheat::Kind>, bool),
    since: f64,
    left: bool,
}
const HELD_AFTER: f64 = 0.4;
const HELD_FOR: f64 = 3.0;

fn held_layout(ui: &Ui, held: &orbiters_core::launcher::StartHeld) -> HeldLayout {
    use orbiters_core::anticheat::Kind;
    let button = |label: &'static str, primary: bool, does: Action| {
        let b = widgets::Button::new(label).variant(if primary { widgets::Variant::Primary } else { widgets::Variant::Secondary }).id_salt(("launcher-held", label));
        let w = b.desired_width(ui);
        (b, w, does)
    };
    let kind = held.why.as_ref().map(|w| w.kind);
    let buttons = match (held.starts_at.is_some(), kind) {
        (true, _) => vec![button(tr("Cancel"), false, Action::GiveUpStart)],
        (false, Some(Kind::Repair)) => vec![button(tr("Try again"), false, Action::StartAgain), button(tr("Repair"), true, Action::RepairAntiCheat)],
        (false, Some(Kind::Refused | Kind::Closed)) => vec![button(tr("Repair"), false, Action::RepairAntiCheat), button(tr("Try again"), true, Action::StartAgain)],
        _ => vec![button(tr("Try again"), true, Action::StartAgain)],
    };
    let taken: f32 = buttons.iter().map(|b| b.1 + 8.0).sum::<f32>() + if held.starts_at.is_none() { 38.0 } else { 0.0 };
    let width = (ui.available_width() - 46.0 - 12.0 - taken - 4.0).max(140.0);
    let now = orbiters_core::visited::now() as i64;
    let lay = |t: Txt, high: f32| ui.painter().layout_job(t.line_height(high).job(width));
    let title = lay(Txt::new(&crate::controller::launcher::held_title(held), 13.5).weight(weight::SEMIBOLD).color(theme::fg()), 19.0);
    let line = lay(Txt::new(&crate::controller::launcher::held_line(held, now), 12.5).color(theme::fg_2()), 18.0);
    let height = (title.size().y + 2.0 + line.size().y + 2.0 * HELD_PAD).max(LINE_H);
    HeldLayout { title, line, buttons, height }
}

/// A start of VRChat that waits for Easy Anti-Cheat, counting down, or that it stopped: why, and what helps.
fn start_held(ui: &mut Ui, cx: &Cx, state: &mut State, rect: Rect, held: &orbiters_core::launcher::StartHeld) {
    let l = held_layout(ui, held);
    if held.starts_at.is_some() {
        // Its line says the seconds left: the next one.
        ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
    }
    let p = ui.painter().clone();
    widgets::frame(&p, rect, 16.0, theme::surface_soft());
    let icon = pos2(rect.left() + 26.0, rect.center().y);
    if held.starts_at.is_some() {
        orbiters_ui::feedback::spinner(&p, icon, 8.0, 2.0, theme::accent());
    } else {
        widgets::icon(&p, icon, icons::WARNING_CIRCLE, 17.0, theme::WARN);
    }
    let top = rect.center().y - (l.title.size().y + 2.0 + l.line.size().y) * 0.5;
    let left = rect.left() + 46.0;
    let (th, tw) = (l.title.size().y, l.title.size().x.max(l.line.size().x));
    p.galley(pos2(left, top), l.title.clone(), theme::fg());
    p.galley(pos2(left, top + th + 2.0), l.line.clone(), theme::fg_2());
    // Easy Anti-Cheat's own words and code, for whoever looks them up.
    if let Some(said) = held.why.as_ref().and_then(crate::controller::launcher::held_said) {
        ui.interact(Rect::from_min_max(pos2(left, rect.top()), pos2(left + tw, rect.bottom())), Id::unique("launcher-held-text"), Sense::hover()).on_hover_text(said);
    }
    let clock = anim::time(ui.ctx());
    let mut right = rect.right() - 12.0;
    if held.starts_at.is_none() {
        let at = Rect::from_center_size(pos2(right - 15.0, rect.center().y), vec2(30.0, 30.0));
        if widgets::activated(&widgets::IconButton::new(icons::X, orbiters_i18n::mark("Dismiss")).size(30.0, 14.0).id_salt("launcher-held-x").show_at(ui, at)) {
            state.act(cx, clock, Action::GiveUpStart);
        }
        right = at.left() - 8.0;
    }
    for (button, w, does) in l.buttons.into_iter().rev() {
        let at = Rect::from_min_size(pos2(right - w, rect.center().y - 16.0), vec2(w, 32.0));
        right = at.left() - 8.0;
        if button.show_at(ui, at).clicked() {
            state.act(cx, clock, does);
        }
    }
}

/// Low Power Mode is on while the Mac is on power: a neutral line and a button to Battery settings.
#[cfg(target_os = "macos")]
fn low_power(ui: &mut Ui, rect: Rect) {
    if said(ui, rect, tr("Low Power Mode is on while this Mac is plugged in: VRChat may run slower."), tr("Battery settings"), "launcher-low-power") {
        crate::mac_display::open_battery_settings();
    }
}

/// macOS's Screen Recording is not given: what is missing for it, and the button that asks macOS.
#[cfg(target_os = "macos")]
fn screen_recording(ui: &mut Ui, cx: &Cx, rect: Rect, needs: crate::state::OrbitNeeds) {
    if said(ui, rect, tr("Orbiters' buttons around VRChat's menus need screen recording."), tr("Allow"), "launcher-screen-recording") {
        cx.ctl.orbit_allow(needs);
    }
}

/// A neutral line with one button; whether it was pressed.
#[cfg(target_os = "macos")]
fn said(ui: &mut Ui, rect: Rect, line: &str, does: &str, id: &str) -> bool {
    let button = widgets::Button::new(does).variant(widgets::Variant::Secondary).id_salt(id);
    let bw = button.desired_width(ui);
    let at = Rect::from_min_size(pos2(rect.right() - 12.0 - bw, rect.center().y - 16.0), vec2(bw, 32.0));
    let p = ui.painter().clone();
    widgets::frame(&p, rect, 16.0, theme::surface_soft());
    widgets::icon(&p, pos2(rect.left() + 26.0, rect.center().y), icons::INFO, 17.0, theme::fg_3());
    widgets::text_truncated(&p, pos2(rect.left() + 46.0, rect.center().y), Align2::LEFT_CENTER, &Txt::new(line, 13.0).color(theme::fg_2()), at.left() - rect.left() - 58.0);
    button.show_at(ui, at).clicked()
}

/// A Mac where VRChat is not set up yet: one button does it all, for the profile chosen (`next`); while it runs, what it is
/// at, the Steam sign-in's QR code among it.
fn mac_setup(ui: &mut Ui, cx: &mut Cx, state: &mut State, index: usize, next: u32) {
    if let Some(EngineSetup::SignIn { qr_url }) = state.data.engine_setup.clone() {
        return super::super::block(ui, cx, index, SIGN_IN_H, |ui, rect| {
            if steam_sign_in(ui, rect, &qr_url) {
                cx.ctl.stop_download(crate::controller::downloads::ENGINE);
            }
        });
    }
    super::super::block(ui, cx, index, LINE_H, |ui, rect| {
        let percent_of = |p: Option<u8>| p.map(|p| format!("{p} %")).unwrap_or_else(|| "…".into());
        let (line, label): (String, Option<&str>) = match state.data.engine_setup.clone() {
            Some(EngineSetup::Downloading { percent }) => (tr!("Getting what runs VRChat on a Mac: {percent} %", percent = percent), None),
            Some(EngineSetup::Installing | EngineSetup::Checking | EngineSetup::SignIn { .. }) => (tr("Setting VRChat up on this Mac…").into(), None),
            Some(EngineSetup::Game { game: false, percent }) => (tr!("Downloading the engine that runs VRChat on a Mac: {progress}", progress = percent_of(percent)), None),
            Some(EngineSetup::Game { game: true, percent }) => (tr!("Downloading VRChat: {progress}", progress = percent_of(percent)), None),
            Some(EngineSetup::Failed(_)) | None => (tr("VRChat can run on this Mac with your Steam account (about 2 GB).").into(), Some(tr("Install & play VRChat"))),
        };
        let installs = label.is_some();
        let button = label.map_or_else(stop_setup, |label| widgets::Button::new(label).variant(widgets::Variant::Primary).id_salt("launcher-engine"));
        let bw = button.desired_width(ui);
        let at = Rect::from_min_size(pos2(rect.right() - 12.0 - bw, rect.center().y - 16.0), vec2(bw, 32.0));
        let p = ui.painter().clone();
        widgets::frame(&p, rect, 16.0, theme::surface_soft());
        if installs {
            widgets::icon(&p, pos2(rect.left() + 26.0, rect.center().y), icons::WARNING_CIRCLE, 17.0, theme::WARN);
        } else {
            orbiters_ui::feedback::spinner(&p, pos2(rect.left() + 26.0, rect.center().y), 8.0, 2.0, theme::accent());
        }
        widgets::text_truncated(&p, pos2(rect.left() + 46.0, rect.center().y), Align2::LEFT_CENTER, &Txt::new(line, 13.0).color(theme::fg_2()), at.left() - rect.left() - 58.0);
        if button.show_at(ui, at).clicked() {
            if installs {
                state.act(cx, anim::time(ui.ctx()), Action::InstallEngine { profile: next });
            } else {
                cx.ctl.stop_download(crate::controller::downloads::ENGINE);
            }
        }
    });
}

/// A record of the Mac's engine that cannot be read: which file (whole on hover), whether it holds Play, and Set aside once
/// it is known to be history (never before: it may be the record of a start that just ended).
fn start_trouble(ui: &mut Ui, cx: &Cx, state: &mut State, rect: Rect, trouble: &orbiters_core::launcher::StartTrouble) {
    let name = std::path::Path::new(&trouble.file).file_name().map_or_else(|| trouble.file.clone(), |n| n.to_string_lossy().into_owned());
    let line = match (trouble.folder, trouble.blocks, trouble.set_aside_in) {
        (true, _, _) => tr!("VRChat's start records cannot be read: check the permissions of {file}.", file = trouble.file.clone()),
        (false, true, Some(seconds)) => tr!("A record of an earlier VRChat start cannot be read ({file}): Play waits {seconds} s, in case it is a start that just ended.", file = name, seconds = seconds),
        (false, true, None) => tr!("VRChat's engine stops at a damaged record ({file}): set it aside to play.", file = name),
        (false, false, _) => tr!("A record of an earlier VRChat start cannot be read ({file}): it no longer holds Play.", file = name),
    };
    let button = (!trouble.folder && trouble.set_aside_in.is_none()).then(|| widgets::Button::new(tr("Set aside")).variant(if trouble.blocks { widgets::Variant::Primary } else { widgets::Variant::Secondary }).id_salt("launcher-set-aside"));
    let bw = button.as_ref().map_or(0.0, |b| b.desired_width(ui));
    let at = Rect::from_min_size(pos2(rect.right() - 12.0 - bw, rect.center().y - 16.0), vec2(bw, 32.0));
    let p = ui.painter().clone();
    widgets::frame(&p, rect, 16.0, theme::surface_soft());
    widgets::icon(&p, pos2(rect.left() + 26.0, rect.center().y), icons::WARNING_CIRCLE, 17.0, if trouble.blocks { theme::WARN } else { theme::fg_3() });
    let text = Rect::from_min_max(pos2(rect.left() + 46.0, rect.top()), pos2(at.left() - 12.0, rect.bottom()));
    widgets::text_truncated(&p, pos2(text.left(), rect.center().y), Align2::LEFT_CENTER, &Txt::new(line, 13.0).color(theme::fg_2()), text.width());
    ui.interact(text, Id::unique("launcher-trouble-file"), Sense::hover()).on_hover_text(trouble.file.clone());
    if let Some(button) = button {
        let clicked = button.show_at(ui, at).on_hover_text(tr("Moves it into the folder Set aside, beside VRChat's engine records: nothing is deleted.")).clicked();
        if clicked {
            state.act(cx, anim::time(ui.ctx()), Action::SetAsideRecord { file: trouble.file.clone() });
        }
    }
}

/// The Play buttons while Where has VRChat make a new instance for the press: the mode pressed turns, as a start does.
fn making(state: &State, play: PlayState) -> PlayState {
    match (play, state.places.making()) {
        (PlayState::Ready, Some(mode)) => PlayState::Starting(mode),
        (play, _) => play,
    }
}

/// A profile's chip: its number and the account last seen on it, how it runs now.
pub(super) fn chip_label(p: &GameProfile) -> String {
    match &p.account {
        Some(name) if !name.is_empty() => format!("{} · {name}", p.profile),
        _ => orbiters_i18n::tr!("Profile {n}", n = p.profile),
    }
}

fn chip_icon(p: &GameProfile) -> (&'static str, egui::Color32) {
    match (p.running, p.starting) {
        (Some(LaunchMode::Vr), _) => (icons::VIRTUAL_REALITY, theme::accent()),
        (Some(LaunchMode::Desktop), _) => (icons::DESKTOP, theme::accent()),
        (None, Some(_)) => (icons::HOURGLASS_MEDIUM, theme::WARN),
        (None, None) => (icons::USER, theme::fg_3()),
    }
}

/// A profile's chip: its account's picture when it is known, with how it runs on it; else the icon alone.
fn chip<'a>(p: &GameProfile, label: &'a str, face: Option<&'a egui::TextureHandle>, next: u32) -> widgets::Chip<'a> {
    let (glyph, tone) = chip_icon(p);
    let chip = widgets::Chip::new(label).selected(p.profile == next);
    match face {
        Some(_) if p.running.is_none() && p.starting.is_none() => chip.person(face),
        Some(_) => chip.person(face).icon(glyph).tone(tone),
        None => chip.icon(glyph).tone(tone),
    }
}

/// What a chip says on hover. `busy`: where one VRChat runs at a time, why this profile does not start now.
fn chip_hint(p: &GameProfile, busy: Option<&'static str>) -> String {
    let whose = if p.assistant { tr("The assistant's VRChat runs on this profile.").to_string() } else { String::new() };
    let state = match (p.running, p.starting) {
        (Some(LaunchMode::Vr), _) => tr("VRChat runs on this profile, in VR."),
        (Some(LaunchMode::Desktop), _) => tr("VRChat runs on this profile, on the desktop."),
        (None, Some(_)) => tr("VRChat is starting on this profile."),
        (None, None) => busy.unwrap_or_else(|| tr("Each VRChat profile keeps its own sign-in: start VRChat on it to use that account.")),
    };
    if whose.is_empty() { state.to_string() } else { format!("{state} {whose}") }
}

/// Whether the chip of `p`, the one chosen, has an × that takes it off the choice: any but the default one's, while no VRChat runs
/// or starts on it.
fn chip_goes(p: &GameProfile, next: u32) -> bool {
    p.profile != 0 && p.profile == next && p.running.is_none() && p.starting.is_none()
}

/// Where one VRChat runs at a time (a Mac): why no other profile starts now, while one runs or starts.
fn one_at_a_time(game: &Game) -> Option<&'static str> {
    match game {
        Game::Running(_) => Some(tr(crate::controller::launcher::ONE_GAME)),
        Game::Starting(_) => Some(tr("Wait for the VRChat starting now")),
        _ => None,
    }
    .filter(|_| !SEVERAL_HERE && orbiters_core::here::HERE.starts_vrchat)
}

/// The Play buttons and the profile choice, as blocks from `index`: what Play can do, and the next block's index.
fn hero_profiles(ui: &mut Ui, cx: &mut Cx, state: &mut State, index: usize, asks: &mut bool) -> (PlayState, usize) {
    let offered = states::profiles(&state.data, state.added_profile);
    let next = states::next_here(&offered, state.chosen_profile);
    let play = making(state, states::play_here(&state.data, &offered, next));
    let repair = state.data.engine_trouble.as_ref().filter(|trouble| !VR_HERE && trouble.repairing && !matches!(state.data.game, Game::Running(_))).map(engine_line);
    let play = match play {
        PlayState::Ready | PlayState::OtherStarting if repair.is_some() => PlayState::Starting(LaunchMode::Desktop),
        // (A download is said on that button instead, with how far it is.)
        PlayState::Ready if state.vr.starts() && state.data.vr.downloading().is_none() => PlayState::Starting(LaunchMode::Vr),
        other => other,
    };
    let invite = invite(state).filter(|_| !state.places.showing);
    let busy = one_at_a_time(&state.data.game);
    match play {
        PlayState::Unavailable => return (play, index),
        PlayState::NotInstalled | PlayState::NoEngine if !VR_HERE => {
            mac_setup(ui, cx, state, index, next);
            return (play, index + 1);
        }
        PlayState::NotInstalled | PlayState::NoEngine => {
            super::super::block(ui, cx, index, LINE_H, |ui, rect| {
                let p = ui.painter();
                widgets::frame(p, rect, 16.0, theme::surface_soft());
                widgets::icon(p, pos2(rect.left() + 26.0, rect.center().y), icons::WARNING_CIRCLE, 17.0, theme::WARN);
                let line = if orbiters_core::here::HERE.starts_vrchat {
                    tr("VRChat isn't installed on this computer: install it from Steam or the Meta app, then come back.")
                } else {
                    tr(crate::controller::launcher::CANNOT_START)
                };
                widgets::text_truncated(p, pos2(rect.left() + 46.0, rect.center().y), Align2::LEFT_CENTER, &Txt::new(line, 13.0).color(theme::fg_2()), rect.width() - 60.0);
            });
            return (play, index + 1);
        }
        _ => {}
    }
    // The chips, wrapped in rows when the page is narrow.
    let caption = Txt::new(tr("VRChat profile"), 12.5).weight(weight::MEDIUM).color(theme::fg_3());
    let caption_w = widgets::text_size(ui, &caption).x + 14.0;
    let new = states::new_profile(&offered);
    let new_label = tr("Another profile");
    let faces: Vec<Option<egui::TextureHandle>> = offered.iter().map(|p| state.profile_face(cx.snap, p)).collect();
    let mut widths: Vec<f32> = offered.iter().zip(&faces).map(|(p, face)| chip(p, &chip_label(p), face.as_ref(), next).width(ui)).collect();
    if new.is_some() {
        widths.push(widgets::Chip::new(new_label).icon(icons::PLUS).width(ui));
    }
    let room = ui.available_width() - caption_w;
    let (places, chips_h) = widgets::flow(&widths, room.max(120.0), CHIP_H, CHIP_GAP);
    // When the chosen profile runs, or a VRChat has not said its profile: one line that says why.
    let hint: Option<String> = if !SEVERAL_HERE {
        // One VRChat at a time: while it runs, why the others do not start.
        busy.filter(|_| matches!(play, PlayState::Running(_) | PlayState::OtherRunning)).map(str::to_owned)
    } else if state.data.unresolved > 0 {
        // A VRChat whose profile is not known yet holds every start: said, rather than a Play that only answers no.
        Some(tr("A VRChat has not said its profile yet: Play waits a minute for it, then asks you before it starts another.").to_string())
    } else if matches!(play, PlayState::Running(_)) {
        Some(orbiters_i18n::tr!("VRChat runs on profile {n}: choose another profile to start one more.", n = next))
    } else {
        None
    };
    let hint_h = if hint.is_some() { 22.0 } else { 0.0 };
    // Under the Play buttons: the favourite headset and the programs that start with VRChat (batch 1216).
    if let Some(why) = super::vr_start::picked(cx) {
        cx.toasts.push(ui.ctx(), orbiters_ui::toast::Kind::Error, why);
    }
    let tools_h = super::vr_start::height(ui, cx, ui.available_width());
    let headset = super::vr_start::favourite_name(&super::vr_start::read(ui.ctx(), cx), &cx.snap.settings.vr_start);
    let clock = anim::time(ui.ctx());
    super::super::block(ui, cx, index, PLAY_H, |ui, row| {
        let gap = 12.0;
        let w = (row.width() - gap) * 0.5;
        let vr = Rect::from_min_size(row.min, vec2(w, row.height()));
        let desk = Rect::from_min_size(pos2(vr.right() + gap, row.top()), vec2(w, row.height()));
        // With several profiles, the buttons say whose VRChat they start.
        let whose = (offered.len() > 1).then(|| match offered.iter().find(|p| p.profile == next).and_then(|p| p.account.clone()).filter(|a| !a.is_empty()) {
            Some(account) => orbiters_i18n::tr!("As {account}", account = account),
            None => orbiters_i18n::tr!("On profile {n}", n = next),
        });
        // A Mac: one button, the desktop game, unless its engine plays in a headset too.
        let two = cx.snap.launcher.vr.plays(&cx.snap.settings.launch);
        // In SteamVR's menus only what starts in the headset (batch 1308, the owner: "Remove the "play on desktop" icon from the steamvr overlay
        // menu"): the window keeps both.
        let buttons = match (two, super::super::in_dashboard()) {
            (true, true) => vec![(row, LaunchMode::Vr)],
            (true, false) => vec![(vr, LaunchMode::Vr), (desk, LaunchMode::Desktop)],
            (false, _) => vec![(row, LaunchMode::Desktop)],
        };
        // While VRChat runs on the chosen profile, a place chosen in Where goes into that game (owner's decision, 2026-12-03).
        let in_game = super::destinations::in_game_label(state);
        for (r, mode) in buttons {
            let whose = if mode == LaunchMode::Vr { super::vr_start::play_line(whose.as_deref(), headset.as_deref()) } else { whose.clone() };
            // A Mac's VRChat on the desktop does not hold Play in VR: the guide says that it closes first.
            let to_vr = mode == LaunchMode::Vr && !VR_HERE && state.data.game == Game::Running(LaunchMode::Desktop);
            let news = if mode == LaunchMode::Vr && !VR_HERE { VrNews::of(&state.data.vr) } else { None };
            let (play, held) = if to_vr { (PlayState::Ready, None) } else { (play, state.places.held()) };
            let id = Id::unique(("play-hangs", mode == LaunchMode::Vr));
            if orbiters_ui::turn::card(ui, id, r, 20.0, |ui| play_button(ui, r, mode, two, play, true, whose.as_deref(), held, in_game, repair.as_deref(), vr_way(cx.snap), news)) {
                // The choice stays on the profile just started, so the buttons say it starts, then runs.
                state.chosen_profile = Some(next);
                // Into the place chosen above (Where), or VRChat's own start.
                if mode == LaunchMode::Vr && !VR_HERE && in_game.is_none() {
                    super::mac_vr::press(state, super::mac_vr::Go::Home(next), r);
                } else {
                    super::destinations::play(state, cx, clock, mode, Some(next));
                }
            }
        }
    });
    // (What follows the buttons has its own room over it, in place of the page's.)
    let between = ui.spacing().item_spacing.y;
    ui.add_space(-between);
    if std::mem::take(asks) {
        ui.add_space(CHOICE_TOP);
        let drawn = super::super::vrchat_link_card::card(ui, cx, index + 1);
        ui.add_space(if drawn { -between } else { -CHOICE_TOP });
    }
    super::super::block(ui, cx, index, tools_h + CHOICE_TOP + chips_h.max(CHIP_H) + hint_h, |ui, rect| {
        if tools_h > 0.0 {
            super::vr_start::row(ui, cx, Rect::from_min_size(rect.min, vec2(rect.width(), tools_h)));
        }
        // The profile choice.
        let top = rect.top() + tools_h + CHOICE_TOP;
        widgets::text(ui.painter(), pos2(rect.left() + 2.0, top + CHIP_H * 0.5), Align2::LEFT_CENTER, &caption);
        let x0 = rect.left() + caption_w;
        for (i, at) in places.iter().enumerate() {
            let r = Rect::from_min_size(pos2(x0 + at.x, top + at.y), vec2(widths[i], CHIP_H));
            match offered.get(i) {
                Some(p) => {
                    let label = chip_label(p);
                    let chip = chip(p, &label, faces[i].as_ref(), next).removable(chip_goes(p, next)).id_salt(("launcher-profile", p.profile));
                    let got = chip.show_at(ui, r);
                    if got.pressed {
                        state.chosen_profile = Some(p.profile);
                    }
                    if got.removed {
                        state.added_profile = state.added_profile.filter(|added| *added != p.profile);
                        state.chosen_profile = None;
                        state.act(cx, clock, Action::ForgetProfile { profile: p.profile });
                    }
                    let mut hint = chip_hint(p, busy);
                    if chip_goes(p, next) {
                        hint = format!("{hint} {}", tr("× takes it off this list: VRChat keeps its sign-in."));
                    }
                    got.response.on_hover_text(hint);
                }
                None => {
                    let got = widgets::Chip::new(new_label).icon(icons::PLUS).id_salt("launcher-profile-new").show_at(ui, r);
                    if got.pressed {
                        state.added_profile = new;
                        state.chosen_profile = new;
                    }
                    got.response.on_hover_text(busy.unwrap_or_else(|| tr("Start VRChat on a profile of its own, to sign in there with another account.")));
                }
            }
        }
        if let Some(line) = hint {
            let y = top + chips_h.max(CHIP_H) + 4.0 + hint_h * 0.5;
            widgets::text_truncated(ui.painter(), pos2(rect.left() + 2.0, y), Align2::LEFT_CENTER, &Txt::new(line, 12.5).color(theme::fg_3()), rect.width());
        }
    });
    if let Some(invite) = invite {
        // The Play buttons above start a VRChat of the chosen profile; the invite's own buttons go to its world.
        let card_play = match states::play(&state.data) {
            _ if repair.is_some() => PlayState::Starting(LaunchMode::Desktop),
            PlayState::Running(mode) => PlayState::Running(mode),
            PlayState::Starting(mode) => PlayState::Starting(mode),
            _ => PlayState::Ready,
        };
        super::super::block(ui, cx, index + 1, INVITE_H, |ui, rect| invite_card(ui, cx, state, rect, &invite, card_play));
        return (play, index + 2);
    }
    (play, index + 1)
}

/// What Play in VR goes through: SteamVR on a PC; on a Mac the way of the start under way, or else the one chosen (none yet: the guide asks).
fn vr_way(snap: &crate::state::Snapshot) -> &'static str {
    use orbiters_core::mac_vr::Link;
    if VR_HERE {
        return tr("With your headset, through SteamVR");
    }
    let (vr, launch) = (&snap.launcher.vr, &snap.settings.launch);
    if vr.run.is_none() && vr.asks_link(launch) {
        return tr("With your Quest");
    }
    match if vr.run.is_some() { vr.run_link } else { launch.mac_vr_link.unwrap_or_default() } {
        Link::Wifi => tr("With your Quest, over Wi-Fi"),
        Link::Cable => tr("With your Quest, over a USB cable"),
    }
}

/// What Play in VR says of the engine on a Mac before anything else.
#[derive(Clone, Copy)]
enum VrNews<'a> {
    /// Whether there is a newer one is being asked: a moment after the app's start.
    Asking,
    /// It or its parts for the headset are being downloaded, and how far.
    Getting(Option<u8>),
    /// It is here, whole: this version.
    Ready(&'a str),
}

impl<'a> VrNews<'a> {
    fn of(vr: &'a orbiters_core::mac_vr::MacVr) -> Option<Self> {
        vr.downloading().map(VrNews::Getting).or(vr.engine_asked.then_some(VrNews::Asking)).or(vr.ready().map(VrNews::Ready))
    }
}

/// A big Play button: VR in Orbiters green, desktop in grey, an icon, a name and what it uses. While it starts, a
/// turning ring and "Starting…"; the other one waits. Returns whether it was pressed.
/// `news`: what VR needs is being got or was just got: said in place of the way, a download over a bar.
/// `held`: why it starts nothing now (the place chosen is closed, or nobody can be asked about it): greyed, with that.
#[allow(clippy::too_many_arguments)]
#[allow(clippy::too_many_arguments)]
fn play_button(ui: &mut Ui, rect: Rect, mode: LaunchMode, two: bool, play: PlayState, big: bool, whose: Option<&str>, held: Option<&str>, in_game: Option<&str>, repair: Option<&str>, vr_way: &str, news: Option<VrNews>) -> bool {
    let ctx = ui.ctx().clone();
    let (label, sub, glyph) = match mode {
        LaunchMode::Vr => (tr("Play in VR"), vr_way, icons::VIRTUAL_REALITY),
        LaunchMode::Desktop if !two => (tr("Play VRChat"), tr("On this Mac, with Obelisk's engine"), icons::DESKTOP),
        LaunchMode::Desktop => (tr("Play in Desktop"), tr("Keyboard and mouse, no headset"), icons::DESKTOP),
    };
    let starting = play == PlayState::Starting(mode);
    // The big buttons stay while VRChat runs on the chosen profile: the one of its mode says so, neither starts a second.
    let running = big && play == PlayState::Running(mode);
    // A place chosen in Where while VRChat runs in this mode: the button goes into the game ("Invite me there", "Join there").
    let in_game = in_game.filter(|_| running && held.is_none());
    let running = running && in_game.is_none();
    let enabled = (play == PlayState::Ready && held.is_none()) || (!big && matches!(play, PlayState::Running(m) if m == mode)) || in_game.is_some();
    let label = in_game.unwrap_or(label);
    let sub = if in_game.is_some() { tr("In the VRChat running now") } else { sub };
    let id = Id::unique(("launcher-play", mode == LaunchMode::Vr, big));
    let resp = ui.interact(rect, id, if enabled { Sense::click() } else { Sense::hover() });
    widgets::note_control(&ctx, label, rect, enabled);
    let pressed = enabled && widgets::pressed_fresh(&resp);
    let hover = anim::toggle(&ctx, id.with("hover"), enabled && resp.hovered(), Spring::SNAPPY);
    let down = anim::toggle(&ctx, id.with("down"), enabled && resp.is_pointer_button_down_on(), Spring::SNAPPY);
    let r = Rect::from_center_size(rect.center(), rect.size() * (1.0 - 0.02 * down));
    let mut p = ui.painter().clone();
    // Held by the place chosen (or, on a Mac, by the VRChat running on another profile), it says why: readable, in grey.
    let held = held.filter(|_| play == PlayState::Ready);
    let grey = held.is_some() || play == PlayState::OtherRunning;
    if !enabled && !starting && !running {
        p.multiply_opacity(if grey { 0.75 } else { 0.4 });
    }
    // The one button of a Mac is the green one.
    let primary = mode == LaunchMode::Vr || !two;
    let (fill, fg, fg2) = if running {
        (theme::alpha(theme::accent(), 0.14), theme::fg(), theme::fg_2())
    } else if grey {
        (theme::control(), theme::fg_2(), theme::fg_2())
    } else if primary {
        (theme::mix(theme::accent(), theme::accent_hover(), hover), theme::on_accent(), theme::alpha(theme::on_accent(), 0.72))
    } else {
        (theme::mix(theme::control(), theme::ink_600(), hover), theme::fg(), theme::fg_3())
    };
    let radius = if big { 20.0 } else { 16.0 };
    widgets::frame(&p, r, radius, fill);
    // The icon in a round of its own, nudged up on hover.
    let chip = if big { 46.0 } else { 0.0 };
    let mut x = r.left() + if big { 18.0 } else { 0.0 };
    if big {
        let c = pos2(x + chip * 0.5, r.center().y - 2.0 * hover);
        p.circle_filled(c, chip * 0.5, if primary { theme::black(0.12) } else { theme::white(0.06) });
        if starting {
            let t = anim::working(&ctx) as f32;
            paint::ring(&p, c, 12.0, 2.5, theme::alpha(fg, 0.25));
            paint::arc(&p, c, 12.0, t * 6.0, 1.9, 2.5, fg);
        } else if running {
            widgets::icon(&p, c, glyph, 24.0, theme::accent());
            widgets::status_dot(&p, c + vec2(17.0, 15.0), widgets::Tone::Ok, true);
        } else {
            widgets::icon(&p, c, glyph, 24.0, fg);
        }
        x += chip + 14.0;
        let (title, sub) = match starting {
            true => (repair.unwrap_or_else(|| tr("Starting VRChat…")), sub),
            false if running => (
                match mode {
                    LaunchMode::Vr => tr("VRChat is running in VR"),
                    LaunchMode::Desktop => tr("VRChat is running on the desktop"),
                },
                tr("On the profile chosen below"),
            ),
            false if play == PlayState::OtherStarting => (label, tr("Wait for the VRChat starting now")),
            false if play == PlayState::OtherRunning => (label, tr("Quit the VRChat running now first")),
            false => (label, sub),
        };
        let news = news.filter(|_| !starting && !running);
        let room = r.right() - x - 14.0;
        // Always said: beside the avatar the button is narrow, and the bar alone says nothing.
        let progress = news.map(|news| {
            let said = match news {
                VrNews::Asking => vec![tr("Looking for a newer engine…").to_string(), tr("Looking…").to_string()],
                VrNews::Ready(version) => vec![tr!("New engine ready: {version}", version = version), tr!("Engine {version} ready", version = version), version.to_string()],
                VrNews::Getting(Some(percent)) => vec![tr!("Downloading what VR needs: {percent} %", percent = percent), tr!("Downloading: {percent} %", percent = percent), format!("{percent} %")],
                VrNews::Getting(None) => vec![tr("Downloading what VR needs…").to_string(), tr("Downloading…").to_string()],
            };
            let last = said.last().cloned().unwrap_or_default();
            said.into_iter().find(|s| widgets::text_size(ui, &Txt::new(s, 12.5)).x <= room).unwrap_or(last)
        });
        if let Some(VrNews::Getting(Some(percent))) = news {
            let track = Rect::from_min_max(pos2(x, r.bottom() - 11.0), pos2(r.right() - 18.0, r.bottom() - 8.0));
            p.rect_filled(track, 1.5, theme::alpha(fg, 0.22));
            p.rect_filled(track.with_max_x(egui::lerp(track.x_range(), f32::from(percent.min(100)) / 100.0)), 1.5, fg);
        }
        let sub: &str = match (whose, starting, running) {
            _ if progress.is_some() => progress.as_deref().unwrap_or_default(),
            (_, false, false) if held.is_some() => held.unwrap_or_default(),
            (Some(w), false, false) if !matches!(play, PlayState::OtherStarting | PlayState::OtherRunning) => w,
            _ => sub,
        };
        // What it uses, when it fits whole; the name alone otherwise.
        let sub = Txt::new(sub, 12.5).color(fg2);
        let fits = widgets::text_size(ui, &sub).x <= room;
        // A name too long for the button is smaller, then on lines of its own: always whole.
        let name = |size: f32| Txt::new(title, size).weight(weight::SEMIBOLD).tracking(-0.01).color(fg);
        let size = [17.0, 15.5].into_iter().find(|size| widgets::text_size(ui, &name(*size)).x <= room);
        let galley = p.layout_job(name(size.unwrap_or(14.5)).line_height(if size.is_some() { 24.0 } else { 18.0 }).job(if size.is_some() { f32::INFINITY } else { room }));
        let fits = fits && galley.rows.len() < 3;
        let h = galley.size().y + if fits { 20.0 } else { 0.0 };
        let top = r.center().y - h * 0.5;
        let under = top + galley.size().y + 11.0;
        p.galley(pos2(x, top), galley, fg);
        if fits {
            widgets::text(&p, pos2(x, under), Align2::LEFT_CENTER, &sub);
        }
    } else {
        // In the invite's card: a pill, the icon and the name centred.
        let name = |size: f32| Txt::new(label, size).weight(weight::SEMIBOLD).color(fg);
        let room = r.width() - 26.0 - 16.0;
        let size = [14.0, 13.0, 12.0].into_iter().find(|size| widgets::text_size(ui, &name(*size)).x <= room).unwrap_or(12.0);
        let txt = name(size);
        let w = widgets::text_size(ui, &txt).x.min(room) + 26.0;
        let x0 = r.center().x - w * 0.5;
        if starting {
            let t = anim::working(&ctx) as f32;
            paint::arc(&p, pos2(x0 + 9.0, r.center().y), 7.0, t * 6.0, 1.9, 2.0, fg);
        } else {
            widgets::icon(&p, pos2(x0 + 9.0, r.center().y), glyph, 17.0, fg);
        }
        widgets::text_truncated(&p, pos2(x0 + 26.0, r.center().y), Align2::LEFT_CENTER, &txt, room);
    }
    if enabled {
        resp.on_hover_cursor(CursorIcon::PointingHand);
    }
    pressed
}

/// A received invite: who, the world with its picture, the instance, the message and when; Play in VR and Play in
/// Desktop accept it; × puts it away. While VRChat runs, one Join button sends it there.
fn invite_card(ui: &mut Ui, cx: &Cx, state: &mut State, rect: Rect, invite: &Invite, play: PlayState) {
    let ctx = ui.ctx().clone();
    let clock = anim::time(&ctx);
    let p = ui.painter().clone();
    // A soft green edge says it is for the person, now.
    paint::shadow(&p, rect, 20.0, vec2(0.0, 10.0), 28.0, -8.0, theme::black(0.35));
    widgets::frame(&p, rect, 20.0, theme::surface_strong());
    paint::stroke_squircle(&p, rect, theme::squircle(20.0), egui::Stroke::new(1.0, theme::alpha(theme::accent(), 0.35)));
    let pad = 16.0;
    let pic_h = rect.height() - 2.0 * pad;
    let pic_w = (pic_h * 16.0 / 9.0).min(rect.width() * 0.4);
    let pic = Rect::from_min_size(rect.min + vec2(pad, pad), vec2(pic_w, pic_h));
    let place = invite.place.clone();
    let world_picture = place.as_ref().and_then(|pl| state.picture(&pl.world_picture));
    let round = theme::squircle(orbiters_ui::looks::inner_radius(20.0, pad, 14.0));
    match &world_picture {
        Some(t) => paint::squircle_texture(&p, pic, [round; 4], t.id(), cover_uv(t.size_vec2(), pic.size()), egui::Color32::WHITE),
        None => {
            let c = widgets::name_color(place.as_ref().map_or("", |pl| pl.world_name.as_str()));
            paint::fill_convex(&p, &paint::squircle_points(pic, round), |at| {
                let t = ((at.x - pic.left()) / pic.width() + (at.y - pic.top()) / pic.height()) * 0.5;
                theme::mix(theme::alpha(c, 0.35), theme::ink_800(), t)
            });
            widgets::icon(&p, pic.center(), icons::GLOBE_HEMISPHERE_WEST, 30.0, theme::alpha(theme::fg(), 0.5));
        }
    }
    // The instance on the picture.
    if let Some(pl) = &place {
        let mut chips = access_name(pl.access).to_string();
        if !pl.region.is_empty() {
            chips = if chips.is_empty() { region_tag(&pl.region) } else { format!("{chips} · {}", region_tag(&pl.region)) };
        }
        if !chips.is_empty() {
            let txt = Txt::new(chips, 11.5).weight(weight::SEMIBOLD).color(theme::fg());
            let w = widgets::text_size(ui, &txt).x + 30.0;
            let chip = Rect::from_min_size(pic.left_bottom() + vec2(8.0, -30.0), vec2(w, 22.0));
            p.rect_filled(chip, theme::radius(11.0), theme::black(0.6));
            widgets::icon(&p, pos2(chip.left() + 12.0, chip.center().y), super::access_icon(pl.access), 12.0, theme::fg());
            widgets::text(&p, pos2(chip.left() + 22.0, chip.center().y), Align2::LEFT_CENTER, &txt);
        }
    }

    let x = pic.right() + 18.0;
    let right = rect.right() - pad;
    let room = right - x - 36.0;
    // Who, and when.
    let from = Rect::from_min_size(pos2(x, rect.top() + pad), vec2(24.0, 24.0));
    let icon = state.face(&invite.from_icon, &invite.from_id);
    widgets::avatar(&p, from, icon.as_ref(), &invite.from_name);
    let who = orbiters_i18n::tr!("{name} invited you", name = invite.from_name);
    let w = widgets::text_truncated(&p, pos2(from.right() + 8.0, from.center().y), Align2::LEFT_CENTER, &Txt::new(who, 13.0).weight(weight::MEDIUM).color(theme::fg_2()), room - 70.0);
    let when = super::super::ago(&ctx, invite.received_at.max(0) as u64, state.now().max(0) as u64);
    widgets::text(&p, pos2(w.right() + 8.0, from.center().y), Align2::LEFT_CENTER, &Txt::new(format!("· {when}"), 12.0).color(theme::fg_4()));
    let close = Rect::from_center_size(pos2(right - 12.0, from.center().y), vec2(30.0, 30.0));
    if widgets::activated(&widgets::IconButton::new(icons::X, orbiters_i18n::mark("Dismiss")).size(30.0, 14.0).id_salt(("launcher-invite-x", &invite.id)).show_at(ui, close)) {
        state.act(cx, clock, Action::Dismiss { id: invite.id.clone() });
    }
    // The world.
    let world = place.as_ref().map(|pl| pl.world_name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| tr("A world").to_string());
    widgets::text_truncated(&p, pos2(x, rect.top() + pad + 46.0), Align2::LEFT_CENTER, &Txt::new(world, 22.0).weight(weight::SEMIBOLD).tracking(-0.015), right - x);
    if !invite.message.trim().is_empty() {
        let quote = format!("“{}”", invite.message.trim());
        widgets::text_truncated(&p, pos2(x, rect.top() + pad + 76.0), Align2::LEFT_CENTER, &Txt::new(quote, 13.5).color(theme::fg_2()), right - x);
    }
    // Both Play buttons, or Join while VRChat runs.
    let bh = 44.0;
    let by = rect.bottom() - pad - bh;
    match play {
        PlayState::Running(mode) => {
            let b = widgets::Button::new(tr("Join now")).icon(icons::ARROW_RIGHT).variant(widgets::Variant::Primary).size(widgets::Size::Lg).id_salt("launcher-invite-join");
            let bw = b.desired_width(ui).max(160.0);
            if b.show_at(ui, Rect::from_min_size(pos2(x, by), vec2(bw, bh))).clicked() {
                // Into the game that runs, through the account's own invite: none is started for it if it is gone by then.
                state.act(cx, clock, Action::AcceptInviteRunning { invite: invite.id.clone(), mode });
            }
        }
        _ => {
            let gap = 10.0;
            let bw = ((right - x - gap) * 0.5).min(220.0);
            if !VR_HERE {
                let two = cx.snap.launcher.vr.plays(&cx.snap.settings.launch);
                for (i, mode) in [LaunchMode::Vr, LaunchMode::Desktop].into_iter().filter(|mode| two || *mode == LaunchMode::Desktop).enumerate() {
                    let at = Rect::from_min_size(pos2(x + (bw + gap) * i as f32, by), vec2(bw, bh));
                    if !play_button(ui, at, mode, two, play, false, None, None, None, None, vr_way(cx.snap), None) {
                        continue;
                    }
                    let profile = states::next_here(&states::profiles(&state.data, state.added_profile), state.chosen_profile);
                    let accept = Action::AcceptInviteOn { invite: invite.id.clone(), mode, profile };
                    if mode == LaunchMode::Vr {
                        super::mac_vr::press(state, super::mac_vr::Go::Do(accept), at);
                    } else {
                        state.act(cx, clock, accept);
                    }
                }
            } else {
            let vr = Rect::from_min_size(pos2(x, by), vec2(bw, bh));
            let desk = Rect::from_min_size(pos2(vr.right() + gap, by), vec2(bw, bh));
            if play_button(ui, vr, LaunchMode::Vr, true, play, false, None, None, None, None, vr_way(cx.snap), None) {
                state.act(cx, clock, Action::AcceptInvite { invite: invite.id.clone(), mode: LaunchMode::Vr });
            }
            if !super::super::in_dashboard() && play_button(ui, desk, LaunchMode::Desktop, true, play, false, None, None, None, None, vr_way(cx.snap), None) {
                state.act(cx, clock, Action::AcceptInvite { invite: invite.id.clone(), mode: LaunchMode::Desktop });
            }
            }
        }
    }
    let more = state.data.invites.iter().filter(|i| i.kind == InviteKind::Invite && !state.dismissed.contains(&i.id)).count().saturating_sub(1);
    if more > 0 {
        let t = orbiters_i18n::tr!("{n} more invites", n = more);
        widgets::text(&p, pos2(right, by + bh * 0.5), Align2::RIGHT_CENTER, &Txt::new(t, 12.0).color(theme::fg_4()));
    }
}

/// The Steam sign-in of a Mac's set-up: the address Steam gave as a QR code, and what to do with it.
fn steam_sign_in(ui: &mut Ui, rect: Rect, qr_url: &str) -> bool {
    let p = ui.painter().clone();
    widgets::frame(&p, rect, 16.0, theme::surface_soft());
    let side = rect.height() - 32.0;
    let card = Rect::from_min_size(pos2(rect.left() + 16.0, rect.top() + 16.0), vec2(side, side));
    // (Black on white whatever the theme: a camera reads it.)
    orbiters_ui::retro::keep(&p, card);
    p.rect_filled(card, theme::radius(12.0), egui::Color32::WHITE);
    // The code's modules, kept from one frame to the next for the same address.
    let id = Id::unique("launcher-steam-qr");
    let kept: Option<(String, usize, std::sync::Arc<Vec<bool>>)> = ui.ctx().data(|d| d.get_temp(id));
    let (n, dark) = match kept {
        Some((url, n, dark)) if url == qr_url => (n, dark),
        _ => {
            let (n, dark) = match qrcode::QrCode::new(qr_url.as_bytes()) {
                Ok(code) => (code.width(), code.to_colors().into_iter().map(|c| c == qrcode::Color::Dark).collect()),
                Err(_) => (0, Vec::new()),
            };
            let dark = std::sync::Arc::new(dark);
            ui.ctx().data_mut(|d| d.insert_temp(id, (qr_url.to_string(), n, dark.clone())));
            (n, dark)
        }
    };
    if n > 0 {
        let inner = card.shrink(10.0);
        let module = inner.width() / n as f32;
        for (i, _) in dark.iter().enumerate().filter(|(_, dark)| **dark) {
            let (x, y) = ((i % n) as f32, (i / n) as f32);
            // A hair wider than a module, so that no light line shows between two dark ones.
            p.rect_filled(Rect::from_min_size(pos2(inner.left() + x * module, inner.top() + y * module), vec2(module + 0.35, module + 0.35)), 0.0, egui::Color32::BLACK);
        }
    }
    let x = card.right() + 20.0;
    let room = rect.right() - 16.0 - x;
    widgets::text_truncated(&p, pos2(x, rect.top() + 40.0), Align2::LEFT_CENTER, &Txt::new(orbiters_ui::retro::caps(tr("Sign in to Steam")), 18.0).weight(weight::SEMIBOLD), room);
    let lines = [
        tr("VRChat is downloaded with your Steam account."),
        tr("1. Open the Steam app on your phone."),
        tr("2. Scan this code with it and approve the sign-in."),
        tr("The download starts by itself after that."),
    ];
    for (i, line) in lines.into_iter().enumerate() {
        widgets::text_truncated(&p, pos2(x, rect.top() + 72.0 + 24.0 * i as f32), Align2::LEFT_CENTER, &Txt::new(line, 13.0).color(if i == 0 || i == 3 { theme::fg_3() } else { theme::fg_2() }), room);
    }
    let stop = stop_setup();
    let bw = stop.desired_width(ui);
    orbiters_ui::feedback::spinner(&p, pos2(x + 8.0, rect.bottom() - 26.0), 7.0, 2.0, theme::accent());
    widgets::text_truncated(&p, pos2(x + 24.0, rect.bottom() - 26.0), Align2::LEFT_CENTER, &Txt::new(tr("Waiting for your phone…"), 12.5).color(theme::fg_3()), room - 24.0 - bw - 12.0);
    stop.show_at(ui, Rect::from_min_size(pos2(rect.right() - 16.0 - bw, rect.bottom() - 42.0), vec2(bw, 32.0))).clicked()
}

/// What gives the set-up up, at any of its steps.
fn stop_setup() -> widgets::Button<'static> {
    widgets::Button::new(tr("Stop")).icon(icons::X).variant(widgets::Variant::Secondary).size(widgets::Size::Sm).id_salt("launcher-engine-stop")
}
