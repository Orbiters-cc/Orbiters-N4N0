//! Home's card of the account's own VRChat profile (REQUEST15 7b), edited where it shows: the text is pressed to
//! change it, the status to choose another, the picture and the banner to choose among what VRChat allows for the
//! account. Every change goes to VRChat only on the person's own press (Enter, Save, a choice), one at a time; the
//! card says Saving, Saved or why not, and VRChat's limits (lengths, VRC+, its pace) before they are hit.

use super::{cover_uv, status_color, status_name, Cx, State};
use crate::controller::vrchat_login::Presence;
use egui::{pos2, vec2, Align2, Color32, CursorIcon, Id, Key, Order, Rect, Sense, Ui, UiBuilder};
use orbiters_core::launcher::{Action, BannerChoice, MyProfile, OwnPicture, PictureKind, ProfileEdit, ProfilePart, Saving, Source, Status, BIO_MAX, SETTABLE_STATUSES, STATUS_TEXT_MAX};
use orbiters_i18n::tr;
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::icons;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::{feedback, paint, popup, widgets};

const BANNER_H: f32 = 86.0;
/// From the banner's foot: the name's line, the status text's, the bio's top.
const NAME_DY: f32 = 18.0;
const TEXT_DY: f32 = 46.0;
const BIO_DY: f32 = 70.0;
/// The line that says why a change did not go, under the status text.
const FAILED_H: f32 = 30.0;
const ICON: f32 = 78.0;
const PAD: f32 = 18.0;
const BIO_LINE: f32 = 19.0;
const BIO_ROWS_IDLE: usize = 3;
const BIO_EDIT_H: f32 = 104.0;
const BUTTONS_H: f32 = 34.0;
/// The own profile not come (a read that failed): asked again after this.
const READ_AGAIN: f64 = 60.0;
/// How long "Saved" stays after VRChat took a change.
const SAVED_FOR: f64 = 3.0;
/// Colours offered for a colour banner.
pub const BANNER_COLOURS: [[u8; 3]; 10] = [
    [59, 130, 246],
    [99, 102, 241],
    [139, 92, 246],
    [236, 72, 153],
    [239, 68, 68],
    [249, 115, 22],
    [234, 179, 8],
    [34, 197, 94],
    [20, 184, 166],
    [71, 85, 105],
];

/// What is being typed.
#[derive(Clone, Debug, PartialEq)]
pub enum Editing {
    StatusText(String),
    Bio(String),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Picker {
    Picture,
    Banner,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum BannerTab {
    #[default]
    Colour,
    Avatar,
    Gallery,
}

/// The card's own state, kept by the launcher's page.
#[derive(Default)]
pub struct Mine {
    pub editing: Option<Editing>,
    picker: Option<(Picker, Rect, f64)>,
    banner_tab: Option<BannerTab>,
    /// The account the profile was asked for, and when (asked again a minute later while it has not come).
    asked_for: Option<(String, f64)>,
    /// The account everything below was typed or chosen on: a switch to another drops all of it (REQUEST15 fix B3).
    account: Option<String>,
    /// The last change pressed, the answers counted when it was pressed, and when: shown at once while VRChat answers,
    /// given back to its field when VRChat refuses it.
    pending: Option<(ProfileEdit, u64, f64)>,
    last: Option<ProfileEdit>,
    /// The page of the chooser's pictures shown (three rows a page).
    picker_page: usize,
    /// When the page first saw the last "Saved".
    saved_seen: Option<(u64, f64)>,
    /// The connecting account's picture (r21), by what it was made from.
    face: Option<(String, egui::TextureHandle)>,
    /// The status menu of the account's own row (owner, 2026-12-03), opened from `Rect` at the time.
    status_pop: Option<(Rect, f64)>,
    /// The status text being typed in it.
    status_draft: Option<String>,
    /// The bio being written in his own profile window.
    modal_bio: Option<String>,
}

impl Mine {
    /// Opens the status menu from `anchor` (the row's status, the own profile's Edit status); pressed again, closes it.
    pub fn open_status(&mut self, anchor: Rect, clock: f64) {
        self.status_pop = if self.status_pop.is_some() { None } else { Some((anchor, clock)) };
        self.status_draft = None;
    }

    /// Whether his bio is being written in his own profile window (Escape is the writing's then).
    pub fn writing_bio(&self) -> bool {
        self.modal_bio.is_some()
    }

    /// Pictures of the page: his bio being written in his own profile.
    pub fn stand_in_writing_bio(&mut self, text: &str) {
        self.modal_bio = Some(text.to_string());
    }

    /// Whether the status menu is open.
    pub fn status_open(&self) -> bool {
        self.status_pop.is_some()
    }

    /// Read again (the list's Read again): the profile and the lists are asked for anew.
    pub fn read_again(&mut self) {
        self.asked_for = None;
    }

    /// The change Try again sends: the last one pressed, only when it is the one that failed.
    fn retry(&self, failed: Option<&Saving>) -> Option<ProfileEdit> {
        match failed {
            Some(Saving::Failed(part, _)) => self.last.clone().filter(|e| e.part() == *part),
            _ => None,
        }
    }

    /// Pictures of the page: a text being typed.
    pub fn stand_in_editing(&mut self, editing: Editing) {
        self.editing = Some(editing);
    }

    /// Pictures of the page: the last change pressed (its Try again).
    pub fn stand_in_last(&mut self, edit: ProfileEdit) {
        self.last = Some(edit);
    }

    /// Pictures of the page: the banner's chooser (on its gallery) or the picture's, opened from `anchor` at `clock`.
    /// Pictures of the page: the status list open under its pill.
    pub fn stand_in_status_list(&mut self, ctx: &egui::Context) {
        popup::open(ctx, status_list_id());
    }

    pub fn stand_in_picker(&mut self, banner: bool, gallery: bool, anchor: Rect, clock: f64) {
        self.picker = Some((if banner { Picker::Banner } else { Picker::Picture }, anchor, clock));
        self.banner_tab = gallery.then_some(BannerTab::Gallery);
    }
}

/// The account whose card this is: the launcher's signed-in account, and only while the sign-in says the same. Signing
/// out (or into another account) masks the card at once, before the launcher's next look replaces its list.
pub(super) fn signed_in(state: &State) -> Option<String> {
    match &state.data.source {
        Source::SignedIn { user_id, .. } if !user_id.is_empty() => match &state.login {
            Some(login) if login.as_deref() != Some(user_id.as_str()) => None,
            _ => Some(user_id.clone()),
        },
        _ => None,
    }
}

/// The card's height at `width` for what it shows now.
fn height(ui: &Ui, state: &State, width: f32) -> f32 {
    if signed_in(state).is_none() {
        return 92.0;
    }
    let bio_h = match &state.mine.editing {
        Some(Editing::Bio(_)) => BIO_EDIT_H + 8.0 + BUTTONS_H,
        _ => {
            let bio = state.data.mine.as_ref().map(|m| m.bio.clone()).unwrap_or_default();
            if bio.trim().is_empty() {
                BIO_LINE
            } else {
                let mut job = Txt::new(bio.trim(), 13.0).line_height(BIO_LINE).job(width - 2.0 * PAD);
                job.wrap.max_rows = BIO_ROWS_IDLE;
                ui.painter().layout_job(job).size().y.max(BIO_LINE)
            }
        }
    };
    BANNER_H + BIO_DY + failed_h(state) + bio_h + PAD
}

/// Why the last change did not go, while it is said (none while another is on its way).
pub(super) fn failed(state: &State) -> Option<String> {
    match state.data.mine.as_ref().and_then(|m| m.saving.as_ref()) {
        Some(Saving::Failed(_, why)) if state.mine.pending.is_none() => Some(why.clone()),
        _ => None,
    }
}

fn failed_h(state: &State) -> f32 {
    if failed(state).is_some() {
        FAILED_H
    } else {
        0.0
    }
}

/// The card, as Home's block `index`.
pub fn card(ui: &mut Ui, cx: &mut Cx, state: &mut State, index: usize) {
    sync_account(state);
    if !state.shown() {
        return;
    }
    // Stream V: connected through VRCX / VRCNext and not signed in here: no card that only offers the sign-in (the friends
    // column's one quiet line says what it adds).
    if signed_in(state).is_none() && cx.snap.vrchat_login.presence() == Presence::SignedOut && super::states::connected(&state.data).is_some() {
        return;
    }
    // The account's own profile is read once its list shows (a read; nothing is sent from it).
    if let Some(account) = signed_in(state) {
        let clock = anim::time(ui.ctx());
        if read_due(state, &account, clock) {
            state.mine.asked_for = Some((account, clock));
            state.act(cx, clock, Action::ReadMine);
        }
    }
    settle(state, anim::time(ui.ctx()));
    let h = height(ui, state, ui.available_width());
    let mut go = None;
    let ask = sign_in_state(cx.snap);
    // r21: a saved session being restored (or signed in, its profile not read yet) is not "signed out".
    let vrchat = cx.snap.vrchat_login.presence();
    let shown = cx.snap.vrchat_login.shown_user().map(|u| u.display_name.clone()).filter(|n| !n.trim().is_empty());
    let face = face(ui, state, &cx.snap.vrchat_login);
    super::super::block(ui, cx, index, h, |ui, rect| {
        if signed_in(state).is_none() && vrchat != Presence::SignedOut {
            connecting(ui, rect, shown.as_deref(), face.as_ref(), vrchat == Presence::SignedIn, cx.snap.account.connecting());
        } else if signed_in(state).is_none() {
            go = sign_in(ui, rect, ask);
        } else {
            draw(ui, cx, state, rect);
        }
    });
    match go {
        Some(SignIn::Vrchat) => cx.go = Some(super::super::Go::VrchatAccount),
        // The Orbiters sign-in, in the browser, as its button says.
        Some(SignIn::Orbiters) => cx.ctl.sign_in(),
        _ => {}
    }
    picker(ui, cx, state);
}

/// Whether the own profile is to be asked for now: until VRChat gave it (a placeholder made by a picture list or a change
/// is not it), once, then a minute after each try, or at once after Read again.
fn read_due(state: &State, account: &str, clock: f64) -> bool {
    let loaded = state.data.mine.as_ref().is_some_and(|m| m.loaded);
    let asked = match &state.mine.asked_for {
        Some((asked, at)) => asked == account && clock - at <= READ_AGAIN,
        None => false,
    };
    // (Nothing is asked of an account still on its way back.)
    !loaded && !asked && !state.held()
}

/// Another account on show (or none): what was typed, chosen or sent for the previous one is dropped, never saved to
/// this one.
pub(super) fn sync_account(state: &mut State) {
    let now = signed_in(state);
    if state.mine.account != now {
        let asked_for = state.mine.asked_for.take().filter(|a| Some(&a.0) == now.as_ref());
        state.mine = Mine { account: now, asked_for, ..Mine::default() };
        state.mine_listed.clear();
    }
}

/// The change as it goes out: bound to the account it was made on, and only while that account's list is on show.
fn bound(state: &State, edit: ProfileEdit) -> Option<Action> {
    let account = state.mine.account.clone().filter(|_| !state.held())?;
    (signed_in(state).as_ref() == Some(&account)).then(|| Action::As { account, action: Box::new(Action::EditProfile(edit)) })
}

/// A press answered: the text goes back to its field when VRChat refused it.
pub(super) fn settle(state: &mut State, clock: f64) {
    let Some(mine) = state.data.mine.as_ref() else { return };
    if let Some((edit, at, _)) = &state.mine.pending {
        if mine.answered > *at {
            if let Some(Saving::Failed(..)) = &mine.saving {
                state.mine.editing = match edit {
                    ProfileEdit::StatusText(t) => Some(Editing::StatusText(t.clone())),
                    ProfileEdit::Bio(t) => Some(Editing::Bio(t.clone())),
                    _ => state.mine.editing.take(),
                };
            }
            state.mine.pending = None;
        }
    }
    if matches!(mine.saving, Some(Saving::Saved(_))) && state.mine.saved_seen.is_none_or(|(n, _)| n != mine.answered) {
        state.mine.saved_seen = Some((mine.answered, clock));
    }
}

/// Why nothing of the account is changed from here: it is signed in on another of the member's computers (batch 1239).
fn not_here(state: &State) -> Option<&'static str> {
    state.data.elsewhere.then(|| if state.data.checking { state.data.elsewhere_why() } else { tr("Change your profile on the computer that is signed in to VRChat.") })
}

/// `resp` with what a press of it does, or why it does nothing.
fn hinted(resp: egui::Response, not_here: Option<&str>, cursor: CursorIcon, does: &str) {
    match not_here {
        Some(why) => resp.on_hover_text(why),
        None => resp.on_hover_cursor(cursor).on_hover_text(does),
    };
}

/// Sends a change the person pressed, shown at once.
pub(super) fn send(state: &mut State, cx: &Cx, clock: f64, edit: ProfileEdit) {
    if state.data.elsewhere {
        return;
    }
    let Some(action) = bound(state, edit.clone()) else {
        // Typed on an account no longer on show: dropped.
        state.mine = Mine { account: signed_in(state), ..Mine::default() };
        return;
    };
    let answered = state.data.mine.as_ref().map_or(0, |m| m.answered);
    state.mine.pending = Some((edit.clone(), answered, clock));
    state.mine.last = Some(edit);
    if !cx.ctl.launcher(action) {
        // Never reached the service: nothing says it is on its way.
        state.mine.pending = None;
    }
}

/// What the card without a VRChat session offers (b1203: Enzo's friend pressed "Sign in to VRChat" while not signed in to
/// Orbiters, landed on Settings whose only button was the Orbiters "Sign in", and the website opened).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SignIn {
    /// The VRChat form, in this app (Settings › VRChat account): Orbiters said yes, or has not answered yet (yes by default).
    Vrchat,
    /// Nobody is signed in to Orbiters here: the Orbiters sign-in first, which opens the browser and says so.
    Orbiters,
    /// The Orbiters sign-in waits in the browser: said, nothing to press.
    FinishInBrowser,
    /// Orbiters said no for this account: said, nothing to press.
    NotOpen,
}

/// [`SignIn`] for the snapshot.
pub(crate) fn sign_in_state(snap: &crate::state::Snapshot) -> SignIn {
    use crate::state::AccountState;
    match snap.account.state {
        AccountState::SigningIn => SignIn::FinishInBrowser,
        // (Unknown is the account not read yet at start: not "signed out", it settles in a moment.)
        AccountState::SignedOut | AccountState::Expired { .. } => SignIn::Orbiters,
        _ if snap.vrchat_login.refused && !snap.vrchat_login.allowed => SignIn::NotOpen,
        _ => SignIn::Vrchat,
    }
}

/// The card without a VRChat sign-in: what it would do, and the way there for `ask` (what was pressed).
fn sign_in(ui: &mut Ui, rect: Rect, ask: SignIn) -> Option<SignIn> {
    use crate::pages::sign_in_words as words;
    let p = ui.painter().clone();
    widgets::frame(&p, rect, theme::CARD_RADIUS, theme::surface());
    paint::stroke_squircle(&p, rect, theme::squircle(theme::CARD_RADIUS), theme::hairline());
    let c = pos2(rect.left() + PAD + 24.0, rect.center().y);
    p.circle_filled(c, 24.0, theme::control());
    widgets::icon(&p, c, icons::USER_CIRCLE, 24.0, theme::fg_3());
    let x = c.x + 40.0;
    let (line, button) = match ask {
        SignIn::Vrchat => (tr("Sign in to change your status, bio, picture and banner from here."), Some(widgets::Button::new(tr("Sign in to VRChat")).icon(icons::SIGN_IN).variant(widgets::Variant::Primary))),
        // Said as what it is: Orbiters, in the browser (its mark, its hint).
        SignIn::Orbiters => (tr(words::HOME_ORBITERS_FIRST), Some(widgets::Button::new(tr(words::SIGN_IN_ORBITERS)).icon(icons::ARROW_SQUARE_OUT).variant(widgets::Variant::Secondary).hint(tr(words::IN_BROWSER)))),
        SignIn::FinishInBrowser => (tr(words::HOME_FINISH), None),
        SignIn::NotOpen => (tr(words::HOME_NOT_OPEN), None),
    };
    let button = button.map(|b| b.size(widgets::Size::Sm).id_salt(("mine-sign-in", ask as u8)));
    let bw = button.as_ref().map_or(0.0, |b| b.desired_width(ui));
    let room = rect.right() - PAD - bw - 16.0 - x;
    widgets::text_truncated(&p, pos2(x, rect.center().y - 11.0), Align2::LEFT_CENTER, &Txt::new(orbiters_ui::retro::caps(tr("Your VRChat profile")), 15.0).weight(weight::SEMIBOLD), room);
    widgets::text_truncated(&p, pos2(x, rect.center().y + 11.0), Align2::LEFT_CENTER, &Txt::new(line, 12.5).color(theme::fg_3()), room);
    let pressed = button.is_some_and(|b| b.show_at(ui, Rect::from_min_size(pos2(rect.right() - PAD - bw, rect.center().y - 16.0), vec2(bw, 32.0))).clicked());
    pressed.then_some(ask)
}

/// The account's picture the sign-in has (its last known one while connecting), made once per picture.
fn face(ui: &Ui, state: &mut State, login: &crate::controller::vrchat_login::Status) -> Option<egui::TextureHandle> {
    let (user, picture) = (login.shown_user()?, login.picture.as_ref()?);
    let key = format!("{}:{}x{}:{}", user.id, picture.width, picture.height, picture.rgba.iter().take(64).map(|b| *b as u32).sum::<u32>());
    if state.mine.face.as_ref().is_none_or(|(k, _)| *k != key) {
        let image = egui::ColorImage::from_rgba_unmultiplied([picture.width as usize, picture.height as usize], &picture.rgba);
        state.mine.face = Some((key, ui.ctx().load_texture("vrchat-connecting-face", image, egui::TextureOptions::LINEAR)));
    }
    state.mine.face.as_ref().map(|(_, t)| t.clone())
}

/// The card while the saved VRChat session is restored (r21): the account's last known name and picture and a quiet
/// spinner, never a sign-in. `signed_in`: VRChat said yes, the profile itself is on its way.
fn connecting(ui: &mut Ui, rect: Rect, name: Option<&str>, face: Option<&egui::TextureHandle>, signed_in: bool, waits: &str) {
    let p = ui.painter().clone();
    widgets::frame(&p, rect, theme::CARD_RADIUS, theme::surface());
    paint::stroke_squircle(&p, rect, theme::squircle(theme::CARD_RADIUS), theme::hairline());
    let c = pos2(rect.left() + PAD + 24.0, rect.center().y);
    match (face, name) {
        (None, None) => {
            p.circle_filled(c, 24.0, theme::control());
            widgets::icon(&p, c, icons::USER_CIRCLE, 24.0, theme::fg_3());
        }
        _ => widgets::avatar(&p, Rect::from_center_size(c, vec2(48.0, 48.0)), face, name.unwrap_or_default()),
    }
    let x = c.x + 40.0;
    let room = rect.right() - PAD - 40.0 - x;
    let title = name.map_or_else(|| tr("Your VRChat profile").to_string(), str::to_string);
    widgets::text_truncated(&p, pos2(x, rect.center().y - 11.0), Align2::LEFT_CENTER, &Txt::new(&title, 15.0).weight(weight::SEMIBOLD), room);
    let line = if signed_in { tr("Reading your VRChat profile…") } else { waits };
    widgets::text_truncated(&p, pos2(x, rect.center().y + 11.0), Align2::LEFT_CENTER, &Txt::new(line, 12.5).color(theme::fg_3()), room);
    orbiters_ui::feedback::spinner(&p, pos2(rect.right() - PAD - 12.0, rect.center().y), 8.0, 2.0, theme::fg_3());
}

/// What a part shows while its change is on the way: the change, at once.
pub(super) fn pending_of<'a>(state: &'a State, part: ProfilePart) -> Option<&'a ProfileEdit> {
    state.mine.pending.as_ref().map(|(e, ..)| e).filter(|e| e.part() == part)
}

fn draw(ui: &mut Ui, cx: &Cx, state: &mut State, rect: Rect) {
    let ctx = ui.ctx().clone();
    let clock = anim::time(&ctx);
    let (data, none) = (state.data.clone(), MyProfile::default());
    let mine = data.mine.as_ref().unwrap_or(&none);
    let Some(me) = &data.me else {
        let p = ui.painter();
        widgets::frame(p, rect, theme::CARD_RADIUS, theme::surface());
        feedback::shimmer(p, rect, theme::CARD_RADIUS);
        return;
    };
    let p = ui.painter().clone();
    paint::shadow(&p, rect, theme::CARD_RADIUS, vec2(0.0, 8.0), 24.0, -8.0, theme::black(0.25));
    widgets::frame(&p, rect, theme::CARD_RADIUS, theme::surface());
    paint::stroke_squircle(&p, rect, theme::squircle(theme::CARD_RADIUS), theme::hairline());

    // Changed on another computer: read here, greyed, and said once on the banner.
    let not_here = not_here(state);
    let sense = if not_here.is_some() { Sense::hover() } else { Sense::click() };
    let faded = if not_here.is_some() { 0.5 } else { 1.0 };
    if not_here.is_some() {
        state.mine.editing = None;
        state.mine.picker = None;
    }

    // The banner, pressed to choose another.
    let banner = Rect::from_min_size(rect.min, vec2(rect.width(), BANNER_H));
    let banner_id = Id::unique("mine-banner");
    let banner_resp = ui.interact(banner, banner_id, sense);
    let banner_hover = anim::toggle(&ctx, banner_id.with("hover"), not_here.is_none() && banner_resp.hovered(), Spring::SNAPPY);
    let (choice, colour, custom) = match pending_of(state, ProfilePart::Banner) {
        Some(ProfileEdit::Banner { choice, colour, custom }) => (choice.clone(), colour.or(mine.banner_colour), custom.clone()),
        _ => (mine.banner.clone(), mine.banner_colour.or(me.look.banner_colour), mine.banner_custom.clone()),
    };
    let banner_url = match choice {
        BannerChoice::Custom if !custom.is_empty() => custom,
        BannerChoice::Avatar => mine.avatar_picture.clone(),
        // Before the profile is read: what the list shows.
        _ if state.data.mine.is_none() => me.look.banner.clone(),
        _ => String::new(),
    };
    // The card's own corners at the top, square where the banner meets the rest of the card.
    let radii = [theme::squircle(theme::CARD_RADIUS), theme::squircle(theme::CARD_RADIUS), 0.0, 0.0];
    match (choice == BannerChoice::Colour).then_some(()).map_or_else(|| state.picture(&banner_url), |_| None) {
        Some(t) => paint::squircle_texture(&p, banner, radii, t.id(), cover_uv(t.size_vec2(), banner.size()), Color32::WHITE),
        None => {
            let [r, g, b] = colour.unwrap_or([60, 70, 110]);
            let c = Color32::from_rgb(r, g, b);
            paint::fill_convex(&p, &paint::squircle_points_corners(banner, radii), |at| {
                let t = ((at.x - banner.left()) / banner.width() * 0.7 + (at.y - banner.top()) / banner.height() * 0.3).clamp(0.0, 1.0);
                theme::mix(c, theme::mix(c, theme::ink_900(), 0.55), t)
            });
        }
    }
    // A veil at its foot, so the picture and the name read over any banner (in the banner's shape: its top corners are the
    // card's, and pointed at, the veil darkens them too).
    paint::fill_convex(&p, &paint::squircle_points_corners(banner, radii), |at| theme::black(0.32 * ((at.y - banner.top()) / banner.height()).powi(2) + 0.12 * banner_hover));
    let change = Txt::new(not_here.map_or_else(|| orbiters_ui::retro::caps(tr("Change banner")), Into::into), 12.0).weight(weight::MEDIUM).color(theme::fg());
    let cw = (widgets::text_size(ui, &change).x + 36.0).min(banner.width() - 24.0);
    let change_rect = Rect::from_min_size(pos2(banner.right() - 12.0 - cw, banner.top() + 12.0), vec2(cw, 26.0));
    p.rect_filled(change_rect, theme::radius(13.0), theme::black(0.45 + 0.2 * banner_hover));
    widgets::icon(&p, pos2(change_rect.left() + 14.0, change_rect.center().y), if not_here.is_some() { icons::INFO } else { icons::IMAGE }, 13.0, theme::fg());
    widgets::text_truncated(&p, pos2(change_rect.left() + 26.0, change_rect.center().y), Align2::LEFT_CENTER, &change, change_rect.width() - 34.0);
    if widgets::activated(&banner_resp) {
        state.mine.picker = Some((Picker::Banner, change_rect, clock));
    }
    // An open chooser stays under what opened it (the page scrolls).
    match &mut state.mine.picker {
        Some((Picker::Banner, anchor, _)) => *anchor = change_rect,
        Some((Picker::Picture, anchor, _)) => *anchor = Rect::from_min_size(pos2(rect.left() + PAD, banner.bottom() - ICON * 0.5), vec2(ICON, ICON)),
        None => {}
    }
    hinted(banner_resp, not_here, CursorIcon::PointingHand, tr("Choose your banner: a colour, your avatar's picture or one of your gallery"));
    // (The member's Explorer points moved to the window's top bar, b1216/shell [4]: `points::top_bar`.)

    // The picture, over the banner's edge, pressed to choose another.
    let pic = Rect::from_min_size(pos2(rect.left() + PAD, banner.bottom() - ICON * 0.5), vec2(ICON, ICON));
    let pic_id = Id::unique("mine-picture");
    let pic_resp = ui.interact(pic.expand(3.0), pic_id, sense);
    let pic_hover = anim::toggle(&ctx, pic_id.with("hover"), not_here.is_none() && pic_resp.hovered(), Spring::SNAPPY);
    let icon_url = match pending_of(state, ProfilePart::Picture) {
        Some(ProfileEdit::Picture(url)) if url.is_empty() => mine.avatar_picture.clone(),
        Some(ProfileEdit::Picture(url)) => url.clone(),
        _ => me.look.icon.clone(),
    };
    p.circle_filled(pic.center(), ICON * 0.5 + 4.0, theme::surface());
    let texture = state.picture(&icon_url);
    widgets::avatar(&p, pic, texture.as_ref(), &me.name);
    if pic_hover > 0.01 {
        p.circle_filled(pic.center(), ICON * 0.5, theme::black(0.45 * pic_hover));
        let mut hp = p.clone();
        hp.multiply_opacity(pic_hover);
        widgets::icon(&hp, pic.center(), icons::PENCIL_SIMPLE, 20.0, theme::fg());
    }
    // Its status dot at its foot.
    let status = match pending_of(state, ProfilePart::Status) {
        Some(ProfileEdit::Status(s)) => *s,
        _ => me.status,
    };
    let dot = pic.right_bottom() - vec2(11.0, 11.0);
    p.circle_filled(dot, 11.0, theme::surface());
    p.circle_filled(dot, 7.5, status_color(status));
    if widgets::activated(&pic_resp) {
        state.mine.picker = Some((Picker::Picture, pic, clock));
    }
    hinted(pic_resp, not_here, CursorIcon::PointingHand, tr("Choose your profile picture"));

    // The name, the status (pressed to choose), what is being saved.
    let x = pic.right() + 16.0;
    let right = rect.right() - PAD;
    let name_y = banner.bottom() + NAME_DY;
    let name = Txt::new(&me.name, 18.0).weight(weight::SEMIBOLD).tracking(-0.01);
    let name_r = widgets::text_truncated(&p, pos2(x, name_y), Align2::LEFT_CENTER, &name, (right - x) * 0.45);
    let status_label = super::status_name(status);
    let st = Txt::new(status_label, 12.5).weight(weight::MEDIUM);
    let sw = widgets::text_size(ui, &st).x + 48.0;
    let status_rect = Rect::from_min_size(pos2(name_r.right() + 12.0, name_y - 14.0), vec2(sw, 28.0));
    let status_id = Id::unique("mine-status");
    let status_resp = ui.interact(status_rect, status_id, sense);
    let sh = anim::toggle(&ctx, status_id.with("hover"), not_here.is_none() && status_resp.hovered() || popup::is_open(&ctx, status_list_id()), Spring::SNAPPY);
    let mut sp = p.clone();
    sp.multiply_opacity(faded);
    // (Busy is a status like the others, no warning: its dot says which.)
    let tint = orbiters_ui::retro::kind(status_color(status));
    sp.rect_filled(status_rect, theme::radius(14.0), theme::mix(theme::alpha(tint, 0.14), theme::alpha(tint, 0.26), sh));
    sp.circle_filled(pos2(status_rect.left() + 15.0, status_rect.center().y), 4.5, status_color(status));
    widgets::text(&sp, pos2(status_rect.left() + 26.0, status_rect.center().y), Align2::LEFT_CENTER, &st);
    widgets::icon(&sp, pos2(status_rect.right() - 13.0, status_rect.center().y), icons::CARET_DOWN, 11.0, theme::fg_2());
    widgets::note_control(&ctx, status_label, status_rect, not_here.is_none());
    let items = status_items();
    let selected = SETTABLE_STATUSES.iter().position(|s| *s == status);
    let pressed = widgets::activated(&status_resp);
    if let Some(i) = popup::list_from(&ctx, status_list_id(), status_rect, pressed, &items, selected, popup::list_width(ui, &items).max(300.0)) {
        let chosen = SETTABLE_STATUSES[i];
        if chosen != me.status {
            send(state, cx, clock, ProfileEdit::Status(chosen));
        }
    }
    hinted(status_resp, not_here, CursorIcon::PointingHand, tr("Choose your status"));
    saving_line(ui, state, mine, Rect::from_min_max(pos2(status_rect.right() + 12.0, name_y - 14.0), pos2(right, name_y + 14.0)), cx, clock);

    // The status text, pressed to type another.
    let text_y = banner.bottom() + TEXT_DY;
    let text_rect = Rect::from_min_max(pos2(x - 8.0, text_y - 15.0), pos2(right, text_y + 15.0));
    let shown_text = match pending_of(state, ProfilePart::StatusText) {
        Some(ProfileEdit::StatusText(t)) => t.clone(),
        _ => me.status_text.clone(),
    };
    match state.mine.editing.clone() {
        Some(Editing::StatusText(mut draft)) => {
            let done = text_editor(ui, Id::unique("mine-status-text"), text_rect, &mut draft, tr("What you are up to"), STATUS_TEXT_MAX);
            match done {
                Some(true) => {
                    state.mine.editing = None;
                    if draft != me.status_text {
                        send(state, cx, clock, ProfileEdit::StatusText(draft));
                    }
                }
                Some(false) => state.mine.editing = None,
                None => state.mine.editing = Some(Editing::StatusText(draft)),
            }
        }
        _ => {
            let placeholder = shown_text.trim().is_empty();
            let line = if placeholder { tr("Add a status text").to_string() } else { shown_text.clone() };
            if not_here.is_some() {
                let line = Txt::new(shown_text.trim(), 13.5).color(theme::fg_3());
                widgets::text_truncated(&p, pos2(text_rect.left() + 8.0, text_rect.center().y), Align2::LEFT_CENTER, &line, text_rect.width() - 16.0);
            } else if editable(ui, Id::unique("mine-status-text-idle"), text_rect, &Txt::new(line, 13.5).color(if placeholder { theme::fg_4() } else { theme::fg_2() }), tr("Change your status text")) {
                state.mine.editing = Some(Editing::StatusText(shown_text));
            }
        }
    }

    // The bio, pressed to write another.
    // Why the last change did not go, in full, with Try again.
    if let Some(why) = failed(state) {
        failed_line(ui, cx, state, Rect::from_min_max(pos2(x - 8.0, text_y + 17.0), pos2(right, text_y + 17.0 + FAILED_H - 4.0)), &why, clock);
    }
    let bio_top = banner.bottom() + BIO_DY + failed_h(state);
    let bio_rect = Rect::from_min_max(pos2(rect.left() + PAD - 8.0, bio_top - 6.0), pos2(right + 8.0, rect.bottom() - PAD + 6.0));
    let shown_bio = match pending_of(state, ProfilePart::Bio) {
        Some(ProfileEdit::Bio(t)) => t.clone(),
        _ => mine.bio.clone(),
    };
    match state.mine.editing.clone() {
        Some(Editing::Bio(mut draft)) => {
            let field = Rect::from_min_size(bio_rect.min, vec2(bio_rect.width(), BIO_EDIT_H));
            let done = bio_editor(ui, field, &mut draft);
            let by = field.bottom() + 8.0;
            let count = Txt::new(format!("{} / {BIO_MAX}", draft.chars().count()), 12.0).color(theme::fg_4());
            widgets::text(ui.painter(), pos2(bio_rect.left() + 4.0, by + BUTTONS_H * 0.5), Align2::LEFT_CENTER, &count);
            let save = widgets::Button::new(tr("Save")).icon(icons::CHECK).variant(widgets::Variant::Primary).size(widgets::Size::Sm).id_salt("mine-bio-save");
            let sw = save.desired_width(ui);
            let cancel = widgets::Button::new(tr("Cancel")).variant(widgets::Variant::Ghost).size(widgets::Size::Sm).id_salt("mine-bio-cancel");
            let cw = cancel.desired_width(ui);
            let saved = save.show_at(ui, Rect::from_min_size(pos2(bio_rect.right() - sw, by), vec2(sw, BUTTONS_H))).clicked();
            let cancelled = cancel.show_at(ui, Rect::from_min_size(pos2(bio_rect.right() - sw - 8.0 - cw, by), vec2(cw, BUTTONS_H))).clicked();
            match (done, saved, cancelled) {
                (Some(true), ..) | (_, true, _) => {
                    state.mine.editing = None;
                    if draft != mine.bio {
                        send(state, cx, clock, ProfileEdit::Bio(draft));
                    }
                }
                (Some(false), ..) | (_, _, true) => state.mine.editing = None,
                _ => state.mine.editing = Some(Editing::Bio(draft)),
            }
        }
        // As it was last read, shown while it is read again: not changed from here meanwhile. Nor through another computer.
        _ if (!mine.loaded || not_here.is_some()) && !shown_bio.trim().is_empty() => {
            let mut job = Txt::new(shown_bio.trim(), 13.0).color(theme::fg_2()).line_height(BIO_LINE).job(bio_rect.width() - 16.0 - 24.0);
            job.wrap.max_rows = BIO_ROWS_IDLE;
            let galley = ui.painter().layout_job(job);
            p.galley(bio_rect.min + vec2(8.0, 6.0), galley, theme::fg_2());
            if not_here.is_none() {
                let mut hp = p.clone();
                hp.multiply_opacity(0.35);
                widgets::icon(&hp, pos2(bio_rect.right() - 14.0, bio_rect.top() + 16.0), icons::PENCIL_SIMPLE, 14.0, theme::fg_3());
            }
        }
        _ if mine.loaded && not_here.is_some() => {}
        _ if !mine.loaded => {
            // Not read yet (or the read failed): its bio is not known, so it is not offered for editing.
            let line = Txt::new(tr("Your bio shows once your profile is read. Read again in the friends list asks VRChat now."), 13.0).color(theme::fg_4());
            widgets::text_truncated(&p, pos2(bio_rect.left() + 8.0, bio_rect.top() + 6.0 + BIO_LINE * 0.5), Align2::LEFT_CENTER, &line, bio_rect.width() - 16.0);
        }
        _ => {
            let empty = shown_bio.trim().is_empty();
            let txt = if empty { Txt::new(tr("Write a few words about you"), 13.0).color(theme::fg_4()) } else { Txt::new(shown_bio.trim(), 13.0).color(theme::fg_2()).line_height(BIO_LINE) };
            let id = Id::unique("mine-bio");
            let resp = ui.interact(bio_rect, id, Sense::click());
            let hover = anim::toggle(&ctx, id.with("hover"), resp.hovered(), Spring::SNAPPY);
            p.rect_filled(bio_rect, theme::radius(10.0), theme::white(0.04 * hover));
            let mut job = txt.job(bio_rect.width() - 16.0 - 24.0);
            job.wrap.max_rows = BIO_ROWS_IDLE;
            let galley = ui.painter().layout_job(job);
            p.galley(bio_rect.min + vec2(8.0, 6.0), galley, theme::fg_2());
            let mut hp = p.clone();
            hp.multiply_opacity(0.35 + 0.65 * hover);
            widgets::icon(&hp, pos2(bio_rect.right() - 14.0, bio_rect.top() + 16.0), icons::PENCIL_SIMPLE, 14.0, theme::fg_3());
            if widgets::activated(&resp) {
                state.mine.editing = Some(Editing::Bio(shown_bio));
            }
            resp.on_hover_cursor(CursorIcon::Text).on_hover_text(tr("Change your bio"));
        }
    }
}

/// A line of text that turns into its field when pressed: a soft well on hover and a pencil.
fn editable(ui: &mut Ui, id: Id, rect: Rect, txt: &Txt, hint: &str) -> bool {
    let ctx = ui.ctx().clone();
    let resp = ui.interact(rect, id, Sense::click());
    let hover = anim::toggle(&ctx, id.with("hover"), resp.hovered(), Spring::SNAPPY);
    let p = ui.painter();
    p.rect_filled(rect, theme::radius(10.0), theme::white(0.045 * hover));
    let r = widgets::text_truncated(p, pos2(rect.left() + 8.0, rect.center().y), Align2::LEFT_CENTER, txt, rect.width() - 40.0);
    let mut hp = p.clone();
    hp.multiply_opacity(0.35 + 0.65 * hover);
    widgets::icon(&hp, pos2((r.right() + 16.0).min(rect.right() - 14.0), rect.center().y), icons::PENCIL_SIMPLE, 13.0, theme::fg_3());
    let pressed = widgets::activated(&resp);
    resp.on_hover_cursor(CursorIcon::Text).on_hover_text(hint);
    pressed
}

/// A one-line field over `rect`, focused, at most `max` characters, its count and ✓ / ×: `Some(true)` saved (Enter
/// or ✓), `Some(false)` put away (Escape or ×), `None` still typing.
fn text_editor(ui: &mut Ui, id: Id, rect: Rect, draft: &mut String, hint: &str, max: usize) -> Option<bool> {
    let p = ui.painter().clone();
    p.rect_filled(rect, theme::radius(10.0), theme::ink_750());
    p.rect_stroke(rect, theme::radius(10.0), egui::Stroke::new(1.5, theme::alpha(theme::accent(), 0.8)), egui::StrokeKind::Outside);
    let count = Txt::new(format!("{} / {max}", draft.chars().count()), 11.5).color(theme::fg_4());
    let count_w = widgets::text_size(ui, &count).x;
    let ok = Rect::from_center_size(pos2(rect.right() - 16.0, rect.center().y), vec2(26.0, 26.0));
    let no = ok.translate(vec2(-30.0, 0.0));
    widgets::text(&p, pos2(no.left() - 8.0, rect.center().y), Align2::RIGHT_CENTER, &count);
    let field = Rect::from_min_max(pos2(rect.left() + 8.0, rect.top() + 4.0), pos2(no.left() - 16.0 - count_w, rect.bottom() - 4.0));
    let mut child = ui.new_child(UiBuilder::new().max_rect(field));
    let font = theme::font(13.5, weight::REGULAR);
    let resp = child.add(
        egui::TextEdit::singleline(draft)
            .id(id)
            .frame(egui::Frame::NONE)
            .char_limit(max)
            .font(font.clone())
            .text_color(theme::fg())
            .hint_text(egui::RichText::new(hint).color(theme::fg_4()).font(font))
            .desired_width(field.width())
            .min_size(field.size()),
    );
    if !resp.has_focus() && !resp.lost_focus() && ui.ctx().memory(|m| m.focused().is_none()) {
        resp.request_focus();
    }
    let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    let escape = ui.input(|i| i.key_pressed(Key::Escape));
    let saved = widgets::activated(&widgets::IconButton::new(icons::CHECK, orbiters_i18n::mark("Save")).size(26.0, 13.0).id_salt(id.with("ok")).show_at(ui, ok));
    let dropped = widgets::activated(&widgets::IconButton::new(icons::X, orbiters_i18n::mark("Cancel")).size(26.0, 13.0).id_salt(id.with("no")).show_at(ui, no));
    if enter || saved {
        Some(true)
    } else if escape || dropped {
        Some(false)
    } else {
        None
    }
}

/// The bio's field: several lines, at most [`BIO_MAX`] characters; Ctrl+Enter saves, Escape puts it away.
fn bio_editor(ui: &mut Ui, rect: Rect, draft: &mut String) -> Option<bool> {
    let p = ui.painter().clone();
    p.rect_filled(rect, theme::radius(12.0), theme::ink_750());
    p.rect_stroke(rect, theme::radius(12.0), egui::Stroke::new(1.5, theme::alpha(theme::accent(), 0.8)), egui::StrokeKind::Outside);
    let inner = rect.shrink2(vec2(10.0, 8.0));
    let mut child = ui.new_child(UiBuilder::new().max_rect(inner));
    let font = theme::font(13.0, weight::REGULAR);
    let id = Id::unique("mine-bio-field");
    let resp = egui::ScrollArea::vertical()
        .id_salt("mine-bio-scroll")
        .max_height(inner.height())
        .show(&mut child, |ui| {
            ui.add(
                egui::TextEdit::multiline(draft)
                    .id(id)
                    .frame(egui::Frame::NONE)
                    .char_limit(BIO_MAX)
                    .font(font.clone())
                    .text_color(theme::fg())
                    .hint_text(egui::RichText::new(tr("Write a few words about you")).color(theme::fg_4()).font(font))
                    .desired_width(inner.width())
                    .desired_rows(4),
            )
        })
        .inner;
    if !resp.has_focus() && !resp.lost_focus() && ui.ctx().memory(|m| m.focused().is_none()) {
        resp.request_focus();
    }
    let save = ui.input(|i| i.modifiers.command && i.key_pressed(Key::Enter));
    let escape = ui.input(|i| i.key_pressed(Key::Escape));
    if save {
        Some(true)
    } else if escape {
        Some(false)
    } else {
        None
    }
}

fn status_list_id() -> Id {
    Id::unique("mine-status").with("list")
}

/// The status list's rows: each status's name, what it means, and its dot in its own colour ([`status_color`], as on the pill, the
/// picture's corner and the friends list).
fn status_items() -> Vec<popup::Item<'static>> {
    let details = status_details();
    SETTABLE_STATUSES.iter().zip(details).map(|(s, d)| popup::Item::new(status_name(*s)).detail(d).dot(status_color(*s))).collect()
}

/// The bio shown for the account: the one on its way to VRChat, else VRChat's (its own profile's read, else the profile
/// window's).
fn shown_bio(state: &State, read: &str) -> String {
    match pending_of(state, ProfilePart::Bio) {
        Some(ProfileEdit::Bio(t)) => t.clone(),
        _ => state.data.mine.as_ref().filter(|m| m.loaded).map_or_else(|| read.to_string(), |m| m.bio.clone()),
    }
}

/// The height of [`own_bio`] at `width`.
pub(super) fn own_bio_height(ui: &Ui, state: &State, width: f32, read: &str) -> f32 {
    let failed = if failed(state).is_some() { FAILED_H } else { 0.0 };
    if state.mine.modal_bio.is_some() {
        return 22.0 + BIO_EDIT_H + 8.0 + BUTTONS_H + 4.0 + failed;
    }
    let shown = shown_bio(state, read);
    let text = if shown.trim().is_empty() { tr("Write a few words about you").to_string() } else { shown.trim().to_string() };
    let galley = ui.painter().layout_job(Txt::new(text, 13.5).line_height(20.0).job(width - 40.0));
    22.0 + galley.size().y + 16.0 + failed
}

/// His bio in his own profile window (owner, 2026-12-04: "make it so I can also change my bio from my own profile page
/// modal"), as the status menu he liked: pressed, it is written in place (512 characters, VRChat's; lines as typed); Save
/// or Ctrl+Enter sends it through the app's VRChat session (the Home card's own path, [`send`]); it shows at once, and
/// VRChat's reason when it refuses, with Try again. Without the app's VRChat sign-in it is only read.
pub(super) fn own_bio(ui: &mut Ui, cx: &mut Cx, state: &mut State, r: Rect, read: &str, clock: f64) {
    sync_account(state);
    settle(state, clock);
    let can = signed_in(state).is_some() && !state.held() && !state.data.elsewhere;
    let (data, none) = (state.data.clone(), MyProfile::default());
    let mine = data.mine.as_ref().unwrap_or(&none);
    let p = ui.painter().clone();
    widgets::text(&p, r.left_top() + vec2(0.0, 6.0), Align2::LEFT_CENTER, &Txt::caps(tr("Bio")));
    saving_line(ui, state, mine, Rect::from_min_max(pos2(r.left() + 80.0, r.top() - 8.0), pos2(r.right(), r.top() + 20.0)), cx, clock);
    let failed_room = if failed(state).is_some() { FAILED_H } else { 0.0 };
    let body = Rect::from_min_max(pos2(r.left(), r.top() + 22.0), pos2(r.right(), r.bottom() - failed_room));
    let shown = shown_bio(state, read);
    match state.mine.modal_bio.clone() {
        Some(mut draft) if can => {
            let field = Rect::from_min_size(body.min, vec2(body.width(), BIO_EDIT_H));
            let done = bio_editor(ui, field, &mut draft);
            let by = field.bottom() + 8.0;
            let count = Txt::new(format!("{} / {BIO_MAX}", draft.chars().count()), 12.0).color(theme::fg_4());
            widgets::text(&p, pos2(body.left() + 4.0, by + BUTTONS_H * 0.5), Align2::LEFT_CENTER, &count);
            let save = widgets::Button::new(tr("Save")).icon(icons::CHECK).variant(widgets::Variant::Primary).size(widgets::Size::Sm).id_salt("own-bio-save");
            let sw = save.desired_width(ui);
            let cancel = widgets::Button::new(tr("Cancel")).variant(widgets::Variant::Ghost).size(widgets::Size::Sm).id_salt("own-bio-cancel");
            let cw = cancel.desired_width(ui);
            let saved = save.show_at(ui, Rect::from_min_size(pos2(body.right() - sw, by), vec2(sw, BUTTONS_H))).clicked();
            let cancelled = cancel.show_at(ui, Rect::from_min_size(pos2(body.right() - sw - 8.0 - cw, by), vec2(cw, BUTTONS_H))).clicked();
            match (done, saved, cancelled) {
                (Some(true), ..) | (_, true, _) => {
                    state.mine.modal_bio = None;
                    if draft != shown {
                        send(state, cx, clock, ProfileEdit::Bio(draft));
                    }
                }
                (Some(false), ..) | (_, _, true) => state.mine.modal_bio = None,
                _ => state.mine.modal_bio = Some(draft),
            }
        }
        _ => {
            state.mine.modal_bio = None;
            let empty = shown.trim().is_empty();
            let txt = if empty { Txt::new(tr("Write a few words about you"), 13.5).color(theme::fg_4()) } else { Txt::new(shown.trim(), 13.5).color(theme::fg_2()).line_height(20.0) };
            let galley = p.layout_job(txt.job(body.width() - 40.0));
            let area = Rect::from_min_size(body.min, vec2(body.width(), galley.size().y + 16.0));
            if can {
                let id = Id::unique("own-bio");
                let resp = ui.interact(area, id, Sense::click());
                let hover = anim::toggle(&ui.ctx().clone(), id.with("hover"), resp.hovered(), Spring::SNAPPY);
                p.rect_filled(area, theme::radius(10.0), theme::white(0.03 + 0.04 * hover));
                widgets::icon(&p, pos2(area.right() - 16.0, area.top() + 16.0), icons::PENCIL_SIMPLE, 14.0, theme::mix(theme::fg_4(), theme::fg_2(), hover));
                widgets::note_control(ui.ctx(), tr("Change your bio"), area, true);
                if widgets::activated(&resp.on_hover_cursor(CursorIcon::Text).on_hover_text(tr("Change your bio"))) {
                    state.mine.modal_bio = Some(shown.clone());
                }
            }
            p.galley(area.min + vec2(10.0, 8.0), galley, theme::fg_2());
        }
    }
    if let Some(why) = failed(state) {
        failed_line(ui, cx, state, Rect::from_min_max(pos2(r.left(), r.bottom() - FAILED_H + 4.0), r.max), &why, clock);
    }
}

/// What each of [`SETTABLE_STATUSES`] means, in its order.
fn status_details() -> [&'static str; 4] {
    [tr("Friends join you without asking"), tr("Friends can join you"), tr("Friends ask before they join"), tr("No invites and no requests")]
}

/// The status shown for the account: the one on its way to VRChat, else VRChat's.
pub(super) fn shown_status(state: &State, me: &orbiters_core::launcher::Friend) -> Status {
    match pending_of(state, ProfilePart::Status) {
        Some(ProfileEdit::Status(s)) => *s,
        _ => me.status,
    }
}

/// The status text shown for the account: the one on its way to VRChat, else VRChat's.
pub(super) fn shown_text(state: &State, me: &orbiters_core::launcher::Friend) -> String {
    match pending_of(state, ProfilePart::StatusText) {
        Some(ProfileEdit::StatusText(t)) => t.clone(),
        _ => me.status_text.clone(),
    }
}

/// The status menu of the account's own row in the friends column (owner, 2026-12-03: "Make it so I can change my
/// status directly from there"): VRChat's four statuses a person may set, the status text, the recent texts VRChat keeps.
/// Each change goes to VRChat on its press, through the app's VRChat session, as the Home card's do ([`send`]): the row
/// and the menu show it at once, and VRChat's reason when it refuses (the row then shows what VRChat has).
pub(super) fn status_popover(ui: &mut Ui, cx: &mut Cx, state: &mut State) {
    let Some((anchor, opened)) = state.mine.status_pop else { return };
    let ctx = ui.ctx().clone();
    let clock = anim::time(&ctx);
    sync_account(state);
    settle(state, clock);
    let data = state.data.clone();
    let Some(me) = data.me.as_ref() else {
        state.mine.status_pop = None;
        return;
    };
    let none = MyProfile::default();
    let mine = data.mine.as_ref().unwrap_or(&none);
    let can = signed_in(state).is_some() && !state.held() && !state.data.elsewhere;
    let status = shown_status(state, me);
    let text_now = shown_text(state, me);
    let recent: Vec<String> = mine.recent_texts.iter().filter(|t| **t != text_now).take(4).cloned().collect();
    let why = failed(state).or_else(|| not_here(state).map(str::to_string)).or_else(|| (!can).then(|| tr("Sign in to VRChat in N4N0 to change your status.").to_string()));
    const W: f32 = 340.0;
    const ROW: f32 = 44.0;
    let h = 16.0 + 26.0 + 8.0 + ROW * 4.0 + 14.0 + 18.0 + 6.0 + 36.0 + if recent.is_empty() { 0.0 } else { 10.0 + 28.0 } + if why.is_some() { 10.0 + 34.0 } else { 0.0 } + 16.0;
    let screen = ctx.content_rect();
    let x = anchor.left().min(screen.right() - W - 12.0).max(screen.left() + 12.0);
    let below = anchor.bottom() + 6.0;
    let y = if below + h > screen.bottom() - 12.0 { (anchor.top() - 6.0 - h).max(screen.top() + 12.0) } else { below };
    let base = Rect::from_min_size(pos2(x, y), vec2(W, h));
    let id = Id::unique("mine-status-menu");
    let pop = popup::popover(&ctx, id.with(opened.to_bits()), anchor, base, true);
    // Over the own profile too (opened from its Edit status): the order of lists.
    let layer = egui::LayerId::new(Order::Tooltip, id);
    orbiters_ui::front::layer(&ctx, layer, true);
    let mut over = ui.new_child(UiBuilder::new().max_rect(screen).layer_id(layer));
    over.set_clip_rect(screen);
    over.multiply_opacity(pop.opacity);
    let rect = pop.rect;
    let p = over.painter().clone();
    paint::shadow(&p, rect, 18.0, vec2(0.0, 14.0), 36.0, -6.0, theme::black(0.5));
    widgets::frame(&p, rect, 18.0, theme::surface_strong());
    paint::stroke_squircle(&p, rect, theme::squircle(18.0), theme::hairline());
    let panel = over.interact(rect, id.with("panel"), Sense::click());
    let inner = rect.shrink(16.0);
    widgets::text(&p, pos2(inner.left(), inner.top() + 13.0), Align2::LEFT_CENTER, &Txt::new(tr("Your status"), 15.0).weight(weight::SEMIBOLD));
    let close = Rect::from_center_size(pos2(inner.right() - 12.0, inner.top() + 13.0), vec2(28.0, 28.0));
    let closed = widgets::activated(&widgets::IconButton::new(icons::X, orbiters_i18n::mark("Close")).size(28.0, 13.0).id_salt("mine-status-menu-close").show_at(&mut over, close));
    saving_line(&mut over, state, mine, Rect::from_min_max(pos2(inner.left() + 110.0, inner.top()), pos2(close.left() - 8.0, inner.top() + 26.0)), cx, clock);
    let mut y = inner.top() + 26.0 + 8.0;
    for (i, (s, detail)) in SETTABLE_STATUSES.iter().zip(status_details()).enumerate() {
        let r = Rect::from_min_size(pos2(inner.left() - 6.0, y), vec2(inner.width() + 12.0, ROW - 4.0));
        let rid = id.with(("status", i));
        let resp = over.interact(r, rid, if can { Sense::click() } else { Sense::hover() });
        let hover = anim::toggle(&ctx, rid.with("hover"), can && resp.hovered(), Spring::SNAPPY);
        let chosen = *s == status;
        let fill = if chosen { orbiters_ui::retro::chosen(theme::alpha(status_color(*s), 0.16), 1.0) } else { theme::white(0.06 * hover) };
        p.rect_filled(r, theme::radius(10.0), fill);
        p.circle_filled(pos2(r.left() + 18.0, r.center().y), 5.5, status_color(*s));
        let name_color = if can { theme::fg() } else { theme::fg_3() };
        widgets::text(&p, pos2(r.left() + 34.0, r.center().y - 8.0), Align2::LEFT_CENTER, &Txt::new(status_name(*s), 13.5).weight(weight::SEMIBOLD).color(name_color));
        widgets::text_truncated(&p, pos2(r.left() + 34.0, r.center().y + 9.0), Align2::LEFT_CENTER, &Txt::new(detail, 11.5).color(theme::fg_3()), r.width() - 70.0);
        if chosen {
            widgets::icon(&p, pos2(r.right() - 18.0, r.center().y), icons::CHECK, 14.0, theme::accent());
        }
        widgets::note_control(&ctx, status_name(*s), r, can);
        if can && widgets::activated(&resp.on_hover_cursor(CursorIcon::PointingHand)) && *s != status {
            send(state, cx, clock, ProfileEdit::Status(*s));
        }
        y += ROW;
    }
    y += 14.0;
    widgets::text(&p, pos2(inner.left(), y + 9.0), Align2::LEFT_CENTER, &Txt::caps(tr("Status text")));
    y += 18.0 + 6.0;
    let field = Rect::from_min_size(pos2(inner.left(), y), vec2(inner.width(), 36.0));
    if can {
        let mut draft = state.mine.status_draft.clone().unwrap_or_else(|| text_now.clone());
        let fid = Id::unique("mine-status-menu-text");
        let focused = ctx.memory(|m| m.has_focus(fid));
        p.rect_filled(field, theme::radius(10.0), theme::ink_750());
        if focused {
            p.rect_stroke(field, theme::radius(10.0), egui::Stroke::new(1.5, theme::alpha(theme::accent(), 0.8)), egui::StrokeKind::Outside);
        }
        let save = Rect::from_center_size(pos2(field.right() - 18.0, field.center().y), vec2(28.0, 28.0));
        let count = Txt::new(format!("{}/{STATUS_TEXT_MAX}", draft.chars().count()), 11.0).color(theme::fg_4());
        let count_w = widgets::text_size(&over, &count).x;
        widgets::text(&p, pos2(save.left() - 6.0, field.center().y), Align2::RIGHT_CENTER, &count);
        let edit_rect = Rect::from_min_max(pos2(field.left() + 10.0, field.top() + 4.0), pos2(save.left() - 12.0 - count_w, field.bottom() - 4.0));
        let mut fu = over.new_child(UiBuilder::new().max_rect(edit_rect));
        let font = theme::font(13.5, weight::REGULAR);
        let resp = fu.add(
            egui::TextEdit::singleline(&mut draft)
                .id(fid)
                .frame(egui::Frame::NONE)
                .char_limit(STATUS_TEXT_MAX)
                .font(font.clone())
                .text_color(theme::fg())
                .hint_text(egui::RichText::new(tr("What you are up to")).color(theme::fg_4()).font(font))
                .desired_width(edit_rect.width())
                .min_size(edit_rect.size()),
        );
        let enter = resp.lost_focus() && over.input(|i| i.key_pressed(Key::Enter));
        let saved = widgets::activated(&widgets::IconButton::new(icons::CHECK, orbiters_i18n::mark("Save")).size(28.0, 13.0).id_salt("mine-status-menu-save").show_at(&mut over, save));
        if (enter || saved) && draft.trim() != me.status_text.trim() {
            send(state, cx, clock, ProfileEdit::StatusText(draft.trim().to_string()));
        }
        state.mine.status_draft = Some(draft);
    } else {
        p.rect_filled(field, theme::radius(10.0), theme::white(0.03));
        let shown = if text_now.is_empty() { tr("No status text").to_string() } else { text_now.clone() };
        widgets::text_truncated(&p, pos2(field.left() + 12.0, field.center().y), Align2::LEFT_CENTER, &Txt::new(shown, 13.5).color(theme::fg_3()), field.width() - 24.0);
    }
    y += 36.0;
    if !recent.is_empty() {
        // The texts used lately, a press puts one back.
        y += 10.0;
        let mut cx_ = inner.left();
        for (i, t) in recent.iter().enumerate() {
            let txt = Txt::new(t, 12.0).color(theme::fg_2());
            let cw = (widgets::text_size(&over, &txt).x + 24.0).min(inner.right() - cx_);
            if cw < 48.0 {
                break;
            }
            let chip = Rect::from_min_size(pos2(cx_, y), vec2(cw, 28.0));
            let cid = id.with(("recent", i));
            let resp = over.interact(chip, cid, if can { Sense::click() } else { Sense::hover() });
            let hover = anim::toggle(&ctx, cid.with("hover"), can && resp.hovered(), Spring::SNAPPY);
            p.rect_filled(chip, theme::radius(14.0), theme::white(0.06 + 0.06 * hover));
            widgets::text_truncated(&p, pos2(chip.left() + 12.0, chip.center().y), Align2::LEFT_CENTER, &txt, cw - 24.0);
            if can && widgets::activated(&resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(t.as_str())) {
                state.mine.status_draft = Some(t.clone());
                send(state, cx, clock, ProfileEdit::StatusText(t.clone()));
            }
            cx_ += cw + 6.0;
        }
        y += 28.0;
    }
    if let Some(why) = why {
        // Why it cannot be done, or why VRChat refused the last change: in full on pointing.
        y += 10.0;
        let band = Rect::from_min_size(pos2(inner.left(), y), vec2(inner.width(), 34.0));
        let tint = if can { theme::DANGER } else { theme::fg_3() };
        p.rect_filled(band, theme::radius(8.0), theme::alpha(tint, 0.1));
        widgets::icon(&p, pos2(band.left() + 16.0, band.center().y), icons::WARNING_CIRCLE, 14.0, tint);
        let r = widgets::text_truncated(&p, pos2(band.left() + 30.0, band.center().y), Align2::LEFT_CENTER, &Txt::new(&why, 12.5).color(theme::mix(tint, theme::fg(), 0.35)), band.width() - 38.0);
        over.interact(r.expand(4.0), id.with("why"), Sense::hover()).on_hover_text(why);
    }
    // Away: a press outside (not on what opened it), Escape (this menu's, not the profile's under it).
    let outside = ctx.input(|i| i.pointer.any_pressed()) && !panel.hovered() && !ctx.pointer_interact_pos().is_some_and(|p| rect.contains(p) || anchor.contains(p));
    let escape = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape));
    if closed || outside || escape {
        state.mine.status_pop = None;
        state.mine.status_draft = None;
    }
}

/// Saving…, Saved, or why a change did not go, with Try again.
fn saving_line(ui: &mut Ui, state: &mut State, mine: &MyProfile, rect: Rect, cx: &Cx, clock: f64) {
    let p = ui.painter().clone();
    let at = pos2(rect.right(), rect.center().y);
    let waiting = state.mine.pending.is_some();
    let _ = cx;
    match &mine.saving {
        _ if waiting => {
            let t = Txt::new(tr("Saving…"), 12.5).color(theme::fg_3());
            let r = widgets::text(&p, at, Align2::RIGHT_CENTER, &t);
            feedback::spinner(&p, pos2(r.left() - 12.0, at.y), 6.0, 2.0, theme::fg_3());
        }
        Some(Saving::Saved(_)) => {
            let Some((_, seen)) = state.mine.saved_seen else { return };
            let left = SAVED_FOR - (clock - seen);
            if left <= 0.0 {
                return;
            }
            let k = anim::toggle(ui.ctx(), Id::unique("mine-saved"), left > 0.4, Spring::SOFT).clamp(0.0, 1.0);
            let mut fp = p.clone();
            fp.multiply_opacity(k);
            let r = widgets::text(&fp, at, Align2::RIGHT_CENTER, &Txt::new(tr("Saved"), 12.5).weight(weight::MEDIUM).color(theme::OK));
            widgets::icon(&fp, pos2(r.left() - 11.0, at.y), icons::CHECK_CIRCLE, 14.0, theme::OK);
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        }
        _ => {}
    }
}

/// Why a change did not go, in a soft red band, and Try again (the same change, sent again on the press).
fn failed_line(ui: &mut Ui, cx: &Cx, state: &mut State, rect: Rect, why: &str, clock: f64) {
    let p = ui.painter().clone();
    p.rect_filled(rect, theme::radius(8.0), theme::alpha(theme::DANGER, 0.1));
    widgets::icon(&p, pos2(rect.left() + 16.0, rect.center().y), icons::WARNING_CIRCLE, 14.0, theme::DANGER);
    let again = widgets::Button::new(tr("Try again")).variant(widgets::Variant::Ghost).size(widgets::Size::Sm).id_salt("mine-again");
    let aw = again.desired_width(ui);
    let mut right = rect.right() - 4.0;
    if let Some(edit) = state.mine.retry(state.data.mine.as_ref().and_then(|m| m.saving.as_ref())) {
        let br = Rect::from_min_size(pos2(right - aw, rect.center().y - 13.0), vec2(aw, 26.0));
        if again.show_at(ui, br).clicked() {
            state.mine.editing = None;
            send(state, cx, clock, edit);
        }
        right -= aw + 6.0;
    }
    let t = Txt::new(why, 12.5).color(theme::mix(theme::DANGER, theme::fg(), 0.35));
    let r = widgets::text_truncated(&p, pos2(rect.left() + 30.0, rect.center().y), Align2::LEFT_CENTER, &t, right - rect.left() - 34.0);
    ui.interact(r.expand(4.0), Id::unique("mine-failed"), Sense::hover()).on_hover_text(why);
}

/// The pictures on page `page` of a chooser showing `per_page` at a time.
fn page_of(count: usize, per_page: usize, page: usize) -> std::ops::Range<usize> {
    let start = (page * per_page).min(count);
    start..(start + per_page).min(count)
}

/// What a chooser says of what VRChat allows, in plain words.
fn picker_note(kind: Picker, tab: BannerTab, mine: &MyProfile, list: Option<&Vec<OwnPicture>>) -> &'static str {
    match (kind, tab) {
        (Picker::Picture, _) if !mine.supporter => tr("Your own icons are a VRC+ feature: with VRC+, upload them in VRChat and choose them here. Without it, your avatar's picture shows."),
        (Picker::Picture, _) if list.is_some_and(Vec::is_empty) => tr("No icons yet: upload one in VRChat (Gallery, Icons), then open this again."),
        (Picker::Picture, _) => tr("Your icons uploaded in VRChat."),
        (Picker::Banner, BannerTab::Colour) => tr("A colour behind your name on your profile."),
        (Picker::Banner, BannerTab::Avatar) => tr("The picture of the avatar you wear, behind your name."),
        (Picker::Banner, BannerTab::Gallery) if !mine.supporter => tr("Gallery pictures are uploaded with VRC+ in VRChat: without it, choose a colour or your avatar's picture."),
        (Picker::Banner, BannerTab::Gallery) if list.is_some_and(Vec::is_empty) => tr("Your gallery is empty: upload a picture in VRChat (Gallery), then open this again."),
        (Picker::Banner, BannerTab::Gallery) => tr("Pictures of your VRChat gallery."),
    }
}

/// The picture or banner chooser, under what opened it; a press outside or Escape puts it away.
fn picker(ui: &mut Ui, cx: &mut Cx, state: &mut State) {
    let Some((kind, anchor, opened)) = state.mine.picker else { return };
    let ctx = ui.ctx().clone();
    let clock = anim::time(&ctx);
    let (data, none) = (state.data.clone(), MyProfile::default());
    let mine = data.mine.as_ref().unwrap_or(&none);
    let w: f32 = 384.0;
    let screen = ctx.content_rect();
    // Towards the card: from what opened it, on its side of the page.
    let x = if anchor.center().x > screen.center().x { anchor.right() - w } else { anchor.left() };
    let x = x.min(screen.right() - w - 16.0).max(screen.left() + 16.0);
    let list = match kind {
        Picker::Picture => mine.icons.clone(),
        Picker::Banner => mine.gallery.clone(),
    };
    let tab = state.mine.banner_tab.unwrap_or(match mine.banner {
        BannerChoice::Colour => BannerTab::Colour,
        BannerChoice::Avatar => BannerTab::Avatar,
        BannerChoice::Custom => BannerTab::Gallery,
    });
    // What the person may choose among is read when the chooser opens (once per run).
    let wanted = match (kind, tab) {
        (Picker::Picture, _) => Some(PictureKind::Icons),
        (Picker::Banner, BannerTab::Gallery) => Some(PictureKind::Gallery),
        _ => None,
    };
    if let Some(want) = wanted {
        if list.is_none() && mine.listing.is_none() && !state.mine_listed.contains(&want) {
            state.mine_listed.push(want);
            state.act(cx, clock, Action::ListPictures(want));
        }
    }
    let thumbs = match (kind, tab) {
        (Picker::Picture, _) => 1 + list.as_ref().map_or(0, Vec::len),
        (Picker::Banner, BannerTab::Gallery) => list.as_ref().map_or(0, Vec::len),
        _ => 0,
    };
    let (gap, per_row) = match kind {
        Picker::Picture => (10.0, 5usize),
        Picker::Banner => (10.0, 3usize),
    };
    let cell = ((w - 32.0 - gap * (per_row - 1) as f32) / per_row as f32).floor();
    let cell_h = if kind == Picker::Picture { cell } else { cell * 9.0 / 16.0 };
    let rows = thumbs.div_ceil(per_row).clamp(1, 3);
    let body_h = match (kind, tab) {
        (Picker::Banner, BannerTab::Colour) => 2.0 * 40.0 + 10.0,
        (Picker::Banner, BannerTab::Avatar) => 96.0,
        _ => rows as f32 * (cell_h + gap) - gap,
    };
    let tabs_h = if kind == Picker::Banner { 44.0 } else { 0.0 };
    let note = picker_note(kind, tab, &mine, list.as_ref());
    let note_galley = ui.painter().layout_job(Txt::new(note, 12.0).color(theme::fg_3()).line_height(16.0).job(w - 32.0));
    let note_h = note_galley.size().y.max(16.0);
    let h = 16.0 + 26.0 + 10.0 + tabs_h + body_h + 12.0 + note_h + 16.0;
    let below = anchor.bottom() + 8.0;
    let y = if below + h > screen.bottom() - 12.0 { (anchor.top() - 8.0 - h).max(screen.top() + 12.0) } else { below };
    let base = Rect::from_min_size(pos2(x, y), vec2(w, h));
    let id = Id::unique("mine-picker");
    let pop = popup::popover(&ctx, id.with(opened.to_bits()), anchor, base, true);
    let layer = egui::LayerId::new(Order::Foreground, id);
    orbiters_ui::front::layer(&ctx, layer, true);
    let mut over = ui.new_child(UiBuilder::new().max_rect(screen).layer_id(layer));
    over.multiply_opacity(pop.opacity);
    let rect = pop.rect;
    let p = over.painter().clone();
    paint::shadow(&p, rect, 18.0, vec2(0.0, 14.0), 36.0, -6.0, theme::black(0.5));
    widgets::frame(&p, rect, 18.0, theme::surface_strong());
    paint::stroke_squircle(&p, rect, theme::squircle(18.0), theme::hairline());
    let panel = over.interact(rect, id.with("panel"), Sense::click());
    let inner = rect.shrink(16.0);
    let title = match kind {
        Picker::Picture => tr("Profile picture"),
        Picker::Banner => tr("Banner"),
    };
    widgets::text(&p, pos2(inner.left(), inner.top() + 13.0), Align2::LEFT_CENTER, &Txt::new(title, 15.0).weight(weight::SEMIBOLD));
    let close = Rect::from_center_size(pos2(inner.right() - 12.0, inner.top() + 13.0), vec2(28.0, 28.0));
    let mut closed = widgets::activated(&widgets::IconButton::new(icons::X, orbiters_i18n::mark("Close")).size(28.0, 13.0).id_salt("mine-picker-close").show_at(&mut over, close));
    let mut y = inner.top() + 26.0 + 10.0;
    let mut chosen: Option<ProfileEdit> = None;
    if kind == Picker::Banner {
        let options = [
            widgets::SegOption::new(BannerTab::Colour, tr("Colour")),
            widgets::SegOption::new(BannerTab::Avatar, tr("Avatar's picture")),
            widgets::SegOption::new(BannerTab::Gallery, tr("Gallery")),
        ];
        let mut t = tab;
        let mut seg = over.new_child(UiBuilder::new().max_rect(Rect::from_min_size(pos2(inner.left(), y), vec2(inner.width(), 34.0))));
        if widgets::segmented(&mut seg, "mine-banner-tab", &mut t, &options, true) {
            state.mine.banner_tab = Some(t);
        }
        y += tabs_h;
    }
    let body = Rect::from_min_size(pos2(inner.left(), y), vec2(inner.width(), body_h));
    match (kind, tab) {
        (Picker::Banner, BannerTab::Colour) => {
            let n = BANNER_COLOURS.len();
            let per = n.div_ceil(2);
            let sz = (body.width() - (per - 1) as f32 * 10.0) / per as f32;
            for (i, [r, g, b]) in BANNER_COLOURS.iter().enumerate() {
                let at = pos2(body.left() + (i % per) as f32 * (sz + 10.0), body.top() + (i / per) as f32 * (40.0 + 10.0));
                let sw = Rect::from_min_size(at, vec2(sz, 40.0));
                let sid = id.with(("swatch", i));
                let resp = over.interact(sw, sid, Sense::click());
                let hv = anim::toggle(&ctx, sid.with("h"), resp.hovered(), Spring::SNAPPY);
                let current = mine.banner == BannerChoice::Colour && mine.banner_colour == Some([*r, *g, *b]);
                // (A colour to choose stays that colour in any look.)
                orbiters_ui::retro::keep(&p, sw);
                p.rect_filled(sw.shrink(2.0 * (1.0 - hv)), theme::radius(10.0), Color32::from_rgb(*r, *g, *b));
                if current {
                    p.rect_stroke(sw.expand(2.0), theme::radius(12.0), egui::Stroke::new(2.0, theme::fg()), egui::StrokeKind::Outside);
                    widgets::icon(&p, sw.center(), icons::CHECK, 16.0, Color32::WHITE);
                }
                if widgets::activated(&resp) {
                    chosen = Some(ProfileEdit::Banner { choice: BannerChoice::Colour, colour: Some([*r, *g, *b]), custom: String::new() });
                }
                resp.on_hover_cursor(CursorIcon::PointingHand);
            }
        }
        (Picker::Banner, BannerTab::Avatar) => {
            let prev = Rect::from_min_size(body.min, vec2(body.height() * 17.0 / 6.0, body.height()).min(vec2(body.width() * 0.55, body.height())));
            match state.picture(&mine.avatar_picture) {
                Some(t) => paint::squircle_texture(&p, prev, [10.0; 4], t.id(), cover_uv(t.size_vec2(), prev.size()), Color32::WHITE),
                None => widgets::frame(&p, prev, 10.0, theme::control()),
            }
            let b = widgets::Button::new(tr("Use it")).icon(icons::CHECK).variant(widgets::Variant::Primary).size(widgets::Size::Sm).id_salt("mine-banner-avatar").enabled(mine.banner != BannerChoice::Avatar);
            let bw = b.desired_width(&over);
            if b.show_at(&mut over, Rect::from_min_size(pos2(body.right() - bw, body.center().y - 16.0), vec2(bw, 32.0))).clicked() {
                chosen = Some(ProfileEdit::Banner { choice: BannerChoice::Avatar, colour: None, custom: String::new() });
            }
        }
        _ => {
            // A grid of the account's own pictures (the picture's chooser begins with the avatar's).
            let mut items: Vec<(String, bool)> = Vec::new();
            if kind == Picker::Picture {
                items.push((String::new(), mine.icon.is_empty()));
            }
            for OwnPicture { url, .. } in list.iter().flatten() {
                let current = match kind {
                    Picker::Picture => *url == mine.icon,
                    Picker::Banner => mine.banner == BannerChoice::Custom && *url == mine.banner_custom,
                };
                items.push((url.clone(), current));
            }
            let listing = mine.listing.is_some() || (wanted.is_some() && list.is_none());
            // Three rows at a time, the others a page away (VRChat lists up to a hundred).
            let per_page = per_row * 3;
            let pages = items.len().div_ceil(per_page).max(1);
            let page = state.mine.picker_page.min(pages - 1);
            let shown = page_of(items.len(), per_page, page);
            if pages > 1 {
                let label = Txt::new(format!("{} / {pages}", page + 1), 12.0).color(theme::fg_3());
                let y = inner.top() + 13.0;
                let next = Rect::from_center_size(pos2(inner.right() - 48.0, y), vec2(26.0, 26.0));
                let prev = next.translate(vec2(-64.0, 0.0));
                widgets::text(&p, pos2((prev.right() + next.left()) * 0.5, y), Align2::CENTER_CENTER, &label);
                if page > 0 && widgets::activated(&widgets::IconButton::new(icons::CARET_LEFT, orbiters_i18n::mark("Previous")).size(26.0, 13.0).id_salt("mine-page-prev").show_at(&mut over, prev)) {
                    state.mine.picker_page = page - 1;
                }
                if page + 1 < pages && widgets::activated(&widgets::IconButton::new(icons::CARET_RIGHT, orbiters_i18n::mark("Next")).size(26.0, 13.0).id_salt("mine-page-next").show_at(&mut over, next)) {
                    state.mine.picker_page = page + 1;
                }
            }
            for (i, (url, current)) in items.iter().enumerate().skip(shown.start).take(shown.len()) {
                let k = i - shown.start;
                let at = pos2(body.left() + (k % per_row) as f32 * (cell + gap), body.top() + (k / per_row) as f32 * (cell_h + gap));
                let r = Rect::from_min_size(at, vec2(cell, cell_h));
                let tid = id.with(("thumb", i));
                let resp = over.interact(r, tid, Sense::click());
                let hv = anim::toggle(&ctx, tid.with("h"), resp.hovered(), Spring::SNAPPY);
                let shown_url = if url.is_empty() { mine.avatar_picture.clone() } else { url.clone() };
                let texture = state.picture(&shown_url);
                let rr = r.shrink(2.0 * (1.0 - hv));
                if kind == Picker::Picture {
                    widgets::avatar(&p, rr, texture.as_ref(), "");
                    if *current {
                        p.circle_stroke(r.center(), r.width() * 0.5 + 2.0, egui::Stroke::new(2.0, theme::accent()));
                    }
                } else {
                    match texture {
                        Some(t) => paint::squircle_texture(&p, rr, [8.0; 4], t.id(), cover_uv(t.size_vec2(), rr.size()), Color32::WHITE),
                        None => widgets::frame(&p, rr, 8.0, theme::control()),
                    }
                    if *current {
                        p.rect_stroke(r.expand(1.0), theme::radius(9.0), egui::Stroke::new(2.0, theme::accent()), egui::StrokeKind::Outside);
                    }
                }
                if url.is_empty() {
                    let tag = Txt::new(tr("Avatar"), 10.5).weight(weight::SEMIBOLD).color(theme::fg());
                    let tw = widgets::text_size(&over, &tag).x + 12.0;
                    let tr_ = Rect::from_center_size(pos2(r.center().x, r.bottom() - 8.0), vec2(tw, 16.0));
                    p.rect_filled(tr_, theme::radius(8.0), theme::black(0.65));
                    widgets::text(&p, tr_.center(), Align2::CENTER_CENTER, &tag);
                }
                if widgets::activated(&resp) && !current {
                    chosen = Some(match kind {
                        Picker::Picture => ProfileEdit::Picture(url.clone()),
                        Picker::Banner => ProfileEdit::Banner { choice: BannerChoice::Custom, colour: None, custom: url.clone() },
                    });
                }
                resp.on_hover_cursor(CursorIcon::PointingHand);
            }
            if listing {
                let c = if shown.is_empty() { body.center() } else { pos2(body.left() + (shown.len() % per_row) as f32 * (cell + gap) + cell * 0.5, body.top() + cell_h * 0.5) };
                feedback::spinner(&p, c, 9.0, 2.5, theme::fg_3());
            }
        }
    }
    // What VRChat allows, in plain words; or why the list did not come, with Try again (it reads the list again).
    let failed_list = wanted.and_then(|w| mine.list_failed.clone().filter(|(k, _)| *k == w));
    match failed_list {
        Some((kind_failed, why)) => {
            let at = pos2(inner.left(), body.bottom() + 12.0);
            let again = widgets::Button::new(tr("Try again")).variant(widgets::Variant::Ghost).size(widgets::Size::Sm).id_salt("mine-list-again");
            let aw = again.desired_width(&over);
            widgets::text_truncated(&p, pos2(at.x, at.y + 13.0), Align2::LEFT_CENTER, &Txt::new(why.as_str(), 12.0).color(theme::DANGER), inner.width() - aw - 8.0);
            if again.show_at(&mut over, Rect::from_min_size(pos2(inner.right() - aw, at.y), vec2(aw, 26.0))).clicked() {
                state.mine_listed.retain(|k| *k != kind_failed);
                state.act(cx, clock, Action::ListPictures(kind_failed));
                state.mine_listed.push(kind_failed);
            }
        }
        None => p.galley(pos2(inner.left(), body.bottom() + 12.0), note_galley, theme::fg_3()),
    }
    if let Some(edit) = chosen {
        send(state, cx, clock, edit);
        closed = true;
    }
    // Away: a press outside (not on what opened it), Escape.
    let outside = ctx.input(|i| i.pointer.any_pressed()) && !panel.hovered() && !ctx.pointer_interact_pos().is_some_and(|p| rect.contains(p) || anchor.contains(p)) && !popup::any_open(&ctx);
    if closed || outside || ctx.input(|i| i.key_pressed(Key::Escape)) {
        state.mine.picker = None;
        state.mine.banner_tab = None;
        state.mine.picker_page = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_core::launcher::sample;
    use std::sync::Arc;

    /// Request16 1: the status list's rows showed an empty grey ring. Each row's dot is filled in its status's colour, the one the pill, the
    /// picture's corner and the friends list show.
    #[test]
    fn the_status_rows_dots_are_their_statuses_colours() {
        let items = status_items();
        assert_eq!(items.len(), SETTABLE_STATUSES.len());
        for (item, status) in items.iter().zip(SETTABLE_STATUSES) {
            assert_eq!(item.label, status_name(status));
            assert_eq!(item.dot, Some(status_color(status)), "{status:?}");
            assert!(item.glyph.is_none(), "{status:?}: no outline glyph beside its dot");
        }
        let colours: std::collections::HashSet<_> = items.iter().filter_map(|i| i.dot).map(|c| c.to_array()).collect();
        assert_eq!(colours.len(), items.len(), "four different colours");
    }

    /// b1203: what Home's card without a VRChat session offers, by state.
    #[test]
    fn the_card_without_a_vrchat_session_offers_what_can_be_done_now() {
        use crate::state::{AccountState, Snapshot};
        let at = |account: AccountState, allowed: bool, refused: bool| {
            let mut s = Snapshot::new(Default::default());
            s.account.state = account;
            (s.vrchat_login.allowed, s.vrchat_login.refused) = (allowed, refused);
            sign_in_state(&s)
        };
        let member = || AccountState::SignedIn { username: "TestMember".into() };
        assert_eq!(at(AccountState::SignedOut, false, false), SignIn::Orbiters);
        assert_eq!(at(AccountState::Expired { username: None }, false, false), SignIn::Orbiters);
        assert_eq!(at(AccountState::SigningIn, false, false), SignIn::FinishInBrowser);
        assert_eq!(at(member(), false, true), SignIn::NotOpen);
        assert_eq!(at(member(), false, false), SignIn::Vrchat, "not answered yet: the VRChat sign-in (yes by default)");
        assert_eq!(at(member(), true, false), SignIn::Vrchat);
        assert_eq!(at(AccountState::Unknown, false, false), SignIn::Vrchat, "the account not read yet is not signed out");
        assert_eq!(at(AccountState::Checking { username: None }, false, false), SignIn::Vrchat);
    }

    #[test]
    fn a_refused_text_goes_back_to_its_field_and_a_saved_one_closes_it() {
        let mut state = State { data: Arc::new(sample()), ..Default::default() };
        state.mine.pending = Some((ProfileEdit::StatusText("afk".into()), 0, 1.0));
        // VRChat has not answered yet: nothing changes.
        settle(&mut state, 2.0);
        assert!(state.mine.pending.is_some() && state.mine.editing.is_none());
        let mut data = sample();
        let mine = data.mine.as_mut().unwrap();
        mine.saving = Some(Saving::Failed(ProfilePart::StatusText, "no".into()));
        mine.answered = 1;
        state.data = Arc::new(data.clone());
        settle(&mut state, 3.0);
        assert_eq!(state.mine.editing, Some(Editing::StatusText("afk".into())), "the words typed are not lost");
        assert!(state.mine.pending.is_none());
        // Typed again and saved.
        state.mine.editing = None;
        state.mine.pending = Some((ProfileEdit::StatusText("afk".into()), 1, 4.0));
        let mine = data.mine.as_mut().unwrap();
        mine.saving = Some(Saving::Saved(ProfilePart::StatusText));
        mine.answered = 2;
        state.data = Arc::new(data);
        settle(&mut state, 5.0);
        assert!(state.mine.editing.is_none() && state.mine.pending.is_none());
        assert_eq!(state.mine.saved_seen, Some((2, 5.0)), "Saved shows from now");
    }

    #[test]
    fn a_draft_typed_on_one_account_is_dropped_when_another_shows() {
        let mut data = sample();
        data.source = Source::SignedIn { user_id: "usr_a".into(), name: String::new() };
        let mut state = State { data: Arc::new(data.clone()), ..Default::default() };
        sync_account(&mut state);
        state.mine.editing = Some(Editing::Bio("written as A".into()));
        state.mine.pending = Some((ProfileEdit::StatusText("A's".into()), 0, 1.0));
        state.mine.last = Some(ProfileEdit::Picture("https://api.vrchat.cloud/api/1/file/file_a/1/file".into()));
        state.mine.picker = Some((Picker::Picture, Rect::NOTHING, 1.0));
        assert!(bound(&state, ProfileEdit::Bio("x".into())).is_some());
        // The person signs in to B: the same frame, before the card can save anything.
        data.source = Source::SignedIn { user_id: "usr_b".into(), name: String::new() };
        state.data = Arc::new(data.clone());
        assert_eq!(bound(&state, ProfileEdit::Bio("written as A".into())), None, "never labelled with B's account");
        sync_account(&mut state);
        assert!(state.mine.editing.is_none() && state.mine.pending.is_none() && state.mine.last.is_none() && state.mine.picker.is_none());
        assert_eq!(state.mine.account.as_deref(), Some("usr_b"));
        // Signed out: nothing is bound.
        data.source = Source::Nothing;
        state.data = Arc::new(data);
        sync_account(&mut state);
        assert_eq!(bound(&state, ProfileEdit::Bio("x".into())), None);
    }

    #[test]
    fn try_again_sends_only_the_change_that_failed() {
        let mut mine = Mine { last: Some(ProfileEdit::Bio("bio".into())), ..Mine::default() };
        assert_eq!(mine.retry(Some(&Saving::Failed(ProfilePart::Bio, "no".into()))), Some(ProfileEdit::Bio("bio".into())));
        assert_eq!(mine.retry(Some(&Saving::Failed(ProfilePart::Picture, "no".into()))), None, "a failed picture never replays the bio");
        assert_eq!(mine.retry(Some(&Saving::Saved(ProfilePart::Bio))), None);
        mine.last = None;
        assert_eq!(mine.retry(Some(&Saving::Failed(ProfilePart::Bio, "no".into()))), None);
    }

    #[test]
    fn every_listed_picture_is_on_a_page() {
        // VRChat lists up to a hundred: each one is on exactly one page (the chooser showed the first 14 before).
        let per_page = 15;
        let pages = 101usize.div_ceil(per_page);
        let shown: Vec<usize> = (0..pages).flat_map(|p| page_of(101, per_page, p)).collect();
        assert_eq!(shown, (0..101).collect::<Vec<_>>());
        assert!(page_of(3, per_page, 5).is_empty());
    }

    #[test]
    fn a_placeholder_profile_is_read_again_and_read_again_asks_at_once() {
        let mut data = sample();
        data.source = Source::SignedIn { user_id: "usr_a".into(), name: String::new() };
        // A picture list came before the profile could be read: a placeholder, not the account's profile.
        data.mine = Some(MyProfile { loaded: false, ..MyProfile::default() });
        let mut state = State { data: Arc::new(data.clone()), ..Default::default() };
        assert!(read_due(&state, "usr_a", 0.0), "a placeholder does not stop the read");
        state.mine.asked_for = Some(("usr_a".into(), 0.0));
        assert!(!read_due(&state, "usr_a", 30.0));
        assert!(read_due(&state, "usr_a", 61.0), "a minute after a try that brought nothing");
        state.mine.read_again();
        assert!(read_due(&state, "usr_a", 31.0), "Read again asks at once");
        data.mine = Some(MyProfile { loaded: true, ..MyProfile::default() });
        state.data = Arc::new(data);
        assert!(!read_due(&state, "usr_a", 500.0));
    }

    #[test]
    fn signing_out_masks_the_card_before_the_list_is_replaced() {
        let mut data = sample();
        data.source = Source::SignedIn { user_id: "usr_a".into(), name: String::new() };
        let mut state = State { data: Arc::new(data), login: Some(Some("usr_a".into())), ..Default::default() };
        sync_account(&mut state);
        state.mine.editing = Some(Editing::Bio("A's words".into()));
        assert_eq!(signed_in(&state).as_deref(), Some("usr_a"));
        // Signed out: the launcher still shows A's list for a moment; the card is no longer A's.
        state.login = Some(None);
        assert_eq!(signed_in(&state), None);
        assert_eq!(bound(&state, ProfileEdit::Bio("A's words".into())), None, "nothing goes");
        sync_account(&mut state);
        assert!(state.mine.editing.is_none(), "A's draft is gone at once");
        // Another account signed in, A's list still on show: the same.
        state.login = Some(Some("usr_b".into()));
        assert_eq!(signed_in(&state), None);
    }

    #[test]
    fn a_change_is_sent_only_as_the_lists_account_and_shown_at_once() {
        let mut data = sample();
        data.source = Source::SignedIn { user_id: "usr_a".into(), name: String::new() };
        let mut state = State { data: Arc::new(data), ..Default::default() };
        let mut sent = Vec::new();
        state.press(1.0, Action::EditProfile(ProfileEdit::Status(Status::Busy)), |a| {
            sent.push(a);
            true
        });
        assert_eq!(sent, [Action::As { account: "usr_a".into(), action: Box::new(Action::EditProfile(ProfileEdit::Status(Status::Busy))) }]);
        state.mine.pending = Some((ProfileEdit::Status(Status::Busy), 0, 1.0));
        assert_eq!(pending_of(&state, ProfilePart::Status), Some(&ProfileEdit::Status(Status::Busy)));
        assert_eq!(pending_of(&state, ProfilePart::Bio), None);
    }
}
