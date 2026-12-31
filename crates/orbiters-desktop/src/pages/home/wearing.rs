//! Wearing (batch 1252): above Where on Home, the avatars worn lately, the person's own private uploads with them, each a card
//! with its picture and name; the one worn now is ringed in the accent and named in the heading. The pinned ones come first, in
//! the order pinned, then the newest worn; the order stands still while Home shows. A press puts the avatar on through Public
//! Avatars' Equip (`controller/public_avatars.rs`): the card shows it at once, and gives it back, with why, when VRChat refuses.
//!
//! It is there for a person signed in to VRChat, or with avatars this computer saw them wear; without either, nothing. What it
//! lists comes from the service (`controller/wearing.rs`), first as it is known here, then with what VRChat says of those nobody
//! named yet. The pins are the VRChat account's, in the settings (`HomeSettings::pins`).

use super::super::Cx;
use super::copies::Picker;
use crate::home_character::elsewhere::Line;
use crate::home_character::{Host, Said};
use crate::controller::avatar_gun::CardKind;
use crate::controller::public_avatars::{Command, Equip, EquipState, Why};
use crate::controller::vrchat_data::{Request, Response, Scope};
use crate::controller::vrchat_login::Presence;
use crate::parts::public_avatars::{drawn, worn_now};
use crate::state::Snapshot;
use crate::worlds::{Picture, Pictures};
use egui::{pos2, vec2, Align2, Color32, CursorIcon, Id, Rect, Sense, TextureHandle, Ui};
use orbiters_core::avatar_history::WornAvatar;
use orbiters_core::settings::PinnedAvatar;
use orbiters_i18n::{mark, tr, tr_ctx};
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::{icons, paint, popup, widgets};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Instant;

/// The heading's row, the room under it, the cards' sizes and gaps: Where's, the cards smaller.
const HEAD_H: f32 = 30.0;
const HEAD_GAP: f32 = 10.0;
const CARD_MIN_W: f32 = 108.0;
const CARD_MAX_W: f32 = 148.0;
const CARD_GAP: f32 = 10.0;
const BODY_H: f32 = 34.0;
const HINT_H: f32 = 28.0;
/// Its text's lines, four at most (a narrow window).
const HINT_LINE: f32 = 17.0;
const RADIUS: f32 = 14.0;
/// How long why an avatar was not put on stays.
const REFUSED_FOR: f64 = 12.0;
/// The pointer rests on a card for so long before its avatar is made ready: one that only passes over them reads nothing.
const RESTS_FOR: f64 = 0.07;

/// A press whose answer never came: the card gives the mark back.
const WAITS_FOR: f64 = 25.0;

/// The pictures not on screen are asked for this long after the list came.
const AHEAD_AFTER: std::time::Duration = std::time::Duration::from_secs(3);

pub const EMPTY: &str = mark("The avatars you wear will show up here.");
pub const PIN: &str = mark("Pin");
pub const UNPIN: &str = mark("Unpin");
pub use crate::parts::public_avatars::GONE;
pub const PREPARING: &str = mark("Getting it ready for Home…");
pub const LOOKING: &str = mark("Looking for your Unity projects…");
pub const UNNAMED: &str = mark("Unnamed avatar");
/// Beside the name of an avatar of the person's own that cannot stand on Home: a press lets them say where it is.
pub const NOWHERE: &str = mark("No Unity project here has it. Choose one…");
pub const UNREADABLE: &str = mark("Its Unity project couldn't be read. Choose another…");

/// An avatar pressed: shown as worn until the service says how it went.
#[derive(Clone, Debug, PartialEq)]
struct Wanted {
    id: String,
    name: String,
    at: f64,
    pressed: Instant,
    /// The number of the press before it, once this one was sent: only a newer one's outcome is this one's.
    sent: Option<u64>,
    /// Those pressed here before it that were not answered: what the service says of them is not another's press.
    over: Vec<String>,
}

/// Why an avatar was not put on.
#[derive(Clone, Debug, PartialEq)]
struct Refused {
    id: String,
    name: String,
    why: Why,
    at: f64,
}

/// What came of asking the service.
struct Came {
    scope: Scope,
    list: Vec<WornAvatar>,
    /// Pictures on this computer of those VRChat gave none for.
    here: Here,
    asked: bool,
}

/// Pictures on this computer: whose, the file and its size.
pub type Here = Vec<(String, PathBuf, u64)>;

fn pictures(here: Here) -> HashMap<String, Picture> {
    here.into_iter().map(|(id, path, size)| (id, Picture::Shot { path, size, width: 512 })).collect()
}

#[derive(Default)]
pub struct State {
    list: Option<Vec<WornAvatar>>,
    /// Pictures on this computer, by avatar.
    here: HashMap<String, Picture>,
    /// Whom the list was asked for, with which avatar worn and which pinned: another is asked again.
    asked_for: Option<(Scope, Option<String>, Vec<String>)>,
    /// The account the list is of ([`account`]).
    whose: String,
    /// The list is what Home showed last ([`super::seen`]): the first answer says the order.
    from_before: bool,
    link: Option<(Sender<Option<Came>>, Receiver<Option<Came>>)>,
    asking: bool,
    /// The order of those not pinned, as first shown on this visit.
    order: Vec<String>,
    visit: Option<u64>,
    page: usize,
    /// The avatar whose card stays in view, whatever becomes of the order: the one just pressed or put on. The arrows let go of it.
    follow: Option<String>,
    worn_before: Option<String>,
    /// "Which one is this avatar?", while it is up.
    picker: Option<Picker>,
    wanted: Option<Wanted>,
    /// The card the pointer or the keyboard is on, and since when.
    points: Option<(String, f64)>,
    refused: Option<Refused>,
    pictures: Option<Pictures>,
    /// Made-up pictures (the screenshot review).
    staged: HashMap<String, TextureHandle>,
    stands_in: bool,
}

/// The cards in their order: the pinned as pinned, then the others as `order` has them (new ones before it, newest first).
fn ordered<'a>(list: &'a [WornAvatar], pins: &[PinnedAvatar], order: &mut Vec<String>) -> Vec<(&'a WornAvatar, bool)> {
    let new: Vec<String> = list.iter().map(|a| a.id.clone()).filter(|id| !order.contains(id)).collect();
    order.splice(0..0, new);
    let of = |id: &String| list.iter().find(|a| a.id == *id);
    let pinned = pins.iter().filter_map(|p| of(&p.id)).map(|a| (a, true));
    let others = order.iter().filter(|id| !pins.iter().any(|p| p.id == **id)).filter_map(of).map(|a| (a, false));
    pinned.chain(others).collect()
}

/// The account whose pins these are: signed in, or on its way back.
fn account(snap: &Snapshot) -> String {
    let login = &snap.vrchat_login;
    login.user.as_ref().or(login.known.as_ref()).map(|u| u.id.clone()).unwrap_or_default()
}

/// The line under the cards, each piece with whether it stands out: which avatar was not put on and why; OSC off, which is no
/// avatar's doing, as the camera tools say it.
fn hint_words(r: &Refused) -> Vec<(String, bool)> {
    if let Why::OscOff(off) = &r.why {
        let (head, line) = crate::osc_off::osc_off_short(*off);
        return vec![(head, true), (format!("   {line}"), false)];
    }
    vec![match r.name.trim() {
        "" => (r.why.says_short(), false),
        name => (format!("{name}: {}", r.why.says_short()), false),
    }]
}

impl Wanted {
    /// What the service's last press says of this one: `None` while it is on its way, else whether it was put on.
    fn outcome(&self, equip: Option<&Equip>) -> Option<Result<(), Why>> {
        let e = equip.filter(|e| e.id == self.id && self.sent.is_some_and(|before| e.serial > before))?;
        match &e.state {
            EquipState::Busy => None,
            EquipState::Worn | EquipState::Chosen => Some(Ok(())),
            EquipState::Failed(why) => Some(Err(why.clone())),
        }
    }

    /// Another was pressed since, on another page or in the menus around the game: that one is shown.
    fn is_past(&self, equip: Option<&Equip>) -> bool {
        equip.is_some_and(|e| self.sent.is_some_and(|before| e.serial > before) && e.id != self.id && !self.over.contains(&e.id))
    }
}

impl State {
    /// The avatar shown as worn: the one just pressed, else the one worn.
    pub fn shown_worn<'a>(&'a self, snap: &'a Snapshot) -> Option<&'a str> {
        self.wanted.as_ref().map(|w| w.id.as_str()).or_else(|| drawn(snap))
    }

    /// The one pressed here, and when: Home shows it before the service has heard of it.
    pub fn pressed(&self) -> Option<(String, Instant)> {
        self.wanted.as_ref().map(|w| (w.id.clone(), w.pressed))
    }

    /// The avatar whose card the pointer rests on.
    pub fn points_at(&self, now: f64) -> Option<&str> {
        self.points.as_ref().filter(|p| now - p.1 >= RESTS_FOR).map(|p| p.0.as_str())
    }

    /// An avatar pressed: shown and sent at once; it takes the place of the one pressed before it.
    fn press(&mut self, a: &WornAvatar, now: f64) {
        self.refused = None;
        let mut over = self.wanted.take().map_or(vec![], |mut w| {
            w.over.push(w.id);
            w.over
        });
        over.retain(|id| *id != a.id);
        self.wanted = Some(Wanted { id: a.id.clone(), name: a.name.clone(), at: now, pressed: Instant::now(), sent: None, over });
        self.follow = Some(a.id.clone());
    }

    /// The page to show, with `fit` cards on each: the one of the avatar that is followed, wherever that has gone.
    fn page_of(&mut self, cards: &[(&WornAvatar, bool)], worn: Option<&str>, fit: usize) -> usize {
        // (Another put on elsewhere, in the game or on another page, comes into view too.)
        if worn != self.worn_before.as_deref() {
            self.worn_before = worn.map(str::to_string);
            self.follow = self.worn_before.clone();
        }
        let at = self.follow.as_ref().and_then(|id| cards.iter().position(|(a, _)| a.id == *id));
        at.map_or(self.page, |i| i / fit).min(cards.len().div_ceil(fit).max(1) - 1)
    }

    /// What the avatar worn is called; nothing while nobody said it.
    pub fn name_worn<'a>(&'a self, cx: &'a crate::state::Snapshot) -> &'a str {
        let Some(id) = self.shown_worn(cx) else { return "" };
        let listed = self.list.as_ref().and_then(|l| l.iter().find(|a| a.id == id)).map(|a| a.name.trim());
        // (One pressed on another page is not in the list yet.)
        let pressed = || cx.public_avatars.equip.as_ref().filter(|e| e.id == id).map(|e| e.name.trim());
        listed.filter(|n| !n.is_empty()).or_else(pressed).unwrap_or_default()
    }

    /// The picture of the avatar worn, for its place on Home while the avatar itself cannot stand there.
    pub fn picture_worn(&mut self, cx: &crate::state::Snapshot, ctl: &crate::backend::Ctl, ctx: &egui::Context) -> Option<TextureHandle> {
        let worn = self.shown_worn(cx)?;
        let a = self.list.as_ref()?.iter().find(|a| a.id == worn)?.clone();
        self.picture(ctl, &Scope::of(cx), &a, ctx)
    }

    /// The pictures of the first avatars here that have one already or on its way.
    pub fn few_pictures(&mut self, snap: &Snapshot, ctl: &crate::backend::Ctl, ctx: &egui::Context, most: usize) -> Vec<TextureHandle> {
        let few: Vec<WornAvatar> = self.list.iter().flatten().take(most * 2).cloned().collect();
        let scope = Scope::of(snap);
        few.iter().filter_map(|a| self.picture(ctl, &scope, a, ctx)).take(most).collect()
    }

    /// "Which one is this avatar?" is up.
    pub fn picking(&self) -> bool {
        self.picker.is_some()
    }

    /// The same, once a frame, over the page.
    pub fn pick(&mut self, ctx: &egui::Context, host: &mut Host) {
        if self.picker.as_mut().is_some_and(|p| !p.show(ctx, host)) {
            self.picker = None;
        }
    }

    /// Puts it up (the screenshot review).
    pub fn stage_picker(&mut self, picker: Picker) {
        self.picker = Some(picker);
    }

    /// Follows the press on its way; `send` puts it to the service.
    fn follow_press(&mut self, snap: &Snapshot, now: f64, send: impl FnOnce(Command)) {
        let equip = snap.public_avatars.equip.as_ref();
        // Followed after all, later than it was waited for (an avatar long to download); or the card says it, on every page.
        let told = |id: &str| snap.avatar_gun.card.as_ref().is_some_and(|c| c.avatar_id == id && matches!(c.kind, CardKind::NotWorn(_)));
        if self.refused.as_ref().is_some_and(|r| worn_now(snap) == Some(r.id.as_str()) || told(&r.id)) {
            self.refused = None;
        }
        let Some(w) = self.wanted.as_mut() else { return };
        if w.sent.is_none() {
            // (One that is on its way gives way to it: the service sees to that.)
            w.sent = Some(equip.map_or(0, |e| e.serial));
            send(Command::Equip { id: w.id.clone(), name: w.name.clone() });
            return;
        }
        if w.is_past(equip) {
            self.wanted = None;
            return;
        }
        match w.outcome(equip) {
            Some(Err(why)) => {
                self.refused = Some(Refused { id: w.id.clone(), name: w.name.clone(), why, at: now });
                if let Some(a) = self.list.iter_mut().flatten().find(|a| a.id == w.id) {
                    a.gone |= matches!(self.refused.as_ref().map(|r| &r.why), Some(Why::NotPublic | Why::NotAllowed | Why::NoPcBuild));
                }
                self.wanted = None;
            }
            Some(Ok(())) => {
                if let Some(a) = self.list.iter_mut().flatten().find(|a| a.id == w.id) {
                    a.gone = false;
                }
                if worn_now(snap) == Some(w.id.as_str()) || now - w.at > WAITS_FOR {
                    self.wanted = None;
                }
            }
            None if now - w.at > WAITS_FOR => self.wanted = None,
            None => {}
        }
    }

    /// Asks the service when somebody else is signed in, another avatar is worn or pinned, or Home was come back to.
    fn ask(&mut self, ui: &Ui, cx: &Cx, pins: &[PinnedAvatar]) {
        if let Some((_, rx)) = &self.link {
            for came in rx.try_iter().collect::<Vec<_>>() {
                let Some(came) = came else {
                    self.asking = false;
                    continue;
                };
                if self.asked_for.as_ref().is_some_and(|(scope, ..)| *scope == came.scope) {
                    self.asking &= !came.asked;
                    if std::mem::take(&mut self.from_before) {
                        self.order.clear();
                    }
                    self.list = Some(came.list);
                    self.here = pictures(came.here);
                }
            }
        }
        if self.stands_in {
            return;
        }
        let account = account(cx.snap);
        if self.whose != account {
            // (Another's is not theirs, not even until theirs came.)
            if self.asked_for.is_some() {
                (self.list, self.wanted, self.refused, self.from_before) = (None, None, None, false);
                self.order.clear();
            }
            self.whose = account;
            // (Whose it is may be known only after the first answers.)
            for seen in [super::seen::now(), super::seen::through()] {
                if self.list.is_none() {
                    self.begin(seen);
                }
            }
        }
        if self.list.is_none() && self.asked_for.is_none() {
            self.begin(super::seen::now());
        }
        let again = self.visit != Some(cx.visit);
        if again {
            self.visit = Some(cx.visit);
            self.order.clear();
            self.page = 0;
            self.follow = self.shown_worn(cx.snap).map(str::to_string);
        }
        let want = (Scope::of(cx.snap), worn_now(cx.snap).map(str::to_string), pins.iter().map(|p| p.id.clone()).collect::<Vec<_>>());
        if self.asking || (!again && self.asked_for.as_ref() == Some(&want)) {
            return;
        }
        let (scope, ids) = (want.0.clone(), want.2.clone());
        self.asked_for = Some(want);
        self.asking = true;
        let tx = self.link.get_or_insert_with(channel).0.clone();
        let (ctl, ctx) = (cx.ctl.clone(), ui.ctx().clone());
        // (One on its way back: what is known without it is of every account of this computer.)
        let keeps = scope.keeps() && scope.vrchat_user().unwrap_or_default() == self.whose;
        let whose = self.whose.clone();
        let spawned = std::thread::Builder::new().name("home-wearing".into()).spawn(move || {
            let mut known = None;
            // What is known here first, at once; then with what VRChat says of the rest.
            for ask in [false, true] {
                if ask && !scope.signed_in() {
                    break;
                }
                let Ok(Response::Wearing(mut list)) = ctl.vrchat_data(scope.clone(), Request::Wearing { ids: ids.clone(), ask }) else { break };
                let here = here(&mut list);
                let whole = ask || list.iter().all(|a| a.known);
                if keeps {
                    super::seen::change(|s| (s.account, s.worn, s.here) = (whose.clone(), list.clone(), here.clone()));
                }
                known = Some(list.clone());
                let _ = tx.send(Some(Came { scope: scope.clone(), list, here, asked: whole }));
                ctx.request_repaint();
                if whole {
                    break;
                }
            }
            let _ = tx.send(None);
            ctx.request_repaint();
            // The pictures of the cards further on are there before they are looked at, after those on screen had their turn.
            if let Some(list) = known.filter(|_| scope.signed_in()) {
                std::thread::sleep(AHEAD_AFTER);
                for a in list.iter().filter(|a| !a.picture.is_empty()) {
                    crate::worlds::keep_avatar_ahead(&ctl, &scope, &a.id, &a.picture);
                }
            }
        });
        self.asking = spawned.is_ok();
    }

    /// What Home showed last, where it is this account's: until the service answers.
    fn begin(&mut self, seen: Option<super::seen::Seen>) {
        if let Some(s) = seen.filter(|s| s.account == self.whose && !s.worn.is_empty()) {
            (self.list, self.here, self.from_before) = (Some(s.worn), pictures(s.here), true);
        }
    }

    /// Lets go of the pictures while Home is not seen.
    pub fn release_pictures(&mut self) -> bool {
        self.pictures.take().is_some()
    }

    pub fn has_unseen_cache(&self) -> bool {
        self.pictures.is_some()
    }

    /// Made-up avatars with these pictures (the screenshot review, tests); `refused`: the last press was, and why.
    pub fn stage(&mut self, ctx: &egui::Context, list: Vec<WornAvatar>, pictures: &dyn Fn(usize) -> egui::ColorImage, refused: Option<(String, Why)>) {
        for (i, a) in list.iter().enumerate().filter(|(_, a)| !a.picture.is_empty()) {
            self.staged.insert(a.id.clone(), ctx.load_texture("wearing-stand-in", pictures(i), egui::TextureOptions::LINEAR));
        }
        self.refused = refused.map(|(name, why)| Refused { id: String::new(), name, why, at: f64::MAX });
        self.list = Some(list);
        self.stands_in = true;
    }

    fn picture(&mut self, ctl: &crate::backend::Ctl, scope: &Scope, a: &WornAvatar, ctx: &egui::Context) -> Option<TextureHandle> {
        if let Some(t) = self.staged.get(&a.id) {
            return Some(t.clone());
        }
        let wanted = match a.picture.is_empty() {
            false => Picture::Avatar { scope: scope.clone(), avatar_id: a.id.clone(), url: a.picture.clone() },
            true => self.here.get(&a.id)?.clone(),
        };
        self.pictures.get_or_insert_with(|| Pictures::with_backend(ctx, Some(ctl.clone()))).get(ctx, &wanted)
    }
}

/// What this computer knows of those VRChat did not name (yet): the picture My Avatar or the thumbnail studio kept, the name the
/// avatar has in a Unity project. (On a worker: files are read.)
fn here(list: &mut [WornAvatar]) -> Here {
    let mut pictures = vec![];
    for a in list.iter().filter(|a| a.picture.is_empty()) {
        let file: Option<PathBuf> = orbiters_projects::avatars::local_thumbnail(&a.id);
        if let Some((path, size)) = file.and_then(|p| p.metadata().ok().map(|m| (p, m.len()))) {
            pictures.push((a.id.clone(), path, size));
        }
    }
    if list.iter().any(|a| a.name.trim().is_empty()) {
        let scan = orbiters_projects::discovery::cached();
        for a in list.iter_mut().filter(|a| a.name.trim().is_empty()) {
            if let Some(found) = scan.projects.iter().flat_map(|p| &p.avatars).find(|p| p.id == a.id) {
                a.name = found.name.trim().to_string();
            }
        }
    }
    pictures
}

/// What a card's press asks.
enum Asked {
    Wear(usize),
    /// Where on this computer it is, from there.
    Copy(usize, Rect),
    Pin(usize, bool),
}

/// A row of a card's menu.
#[derive(Clone, Copy, PartialEq)]
enum Row {
    Wear,
    Pin(bool),
    Copy,
    Name,
    Id,
}

impl Row {
    fn item(&self) -> popup::Item<'static> {
        match self {
            Row::Wear => popup::Item::new(tr("Wear it")).icon(icons::T_SHIRT),
            Row::Pin(true) => popup::Item::new(tr(PIN)).icon(icons::PUSH_PIN),
            Row::Pin(false) => popup::Item::new(tr(UNPIN)).icon(icons::PUSH_PIN_SLASH),
            Row::Copy => popup::Item::new(tr("Choose its Unity project…")).icon(icons::CUBE),
            Row::Name => popup::Item::new(tr("Copy name")).icon(icons::TEXT_T),
            Row::Id => popup::Item::new(tr("Copy ID")).icon(icons::TAG),
        }
    }
}

/// The section, at `index` among Home's blocks; nothing without an account or a history. `said`: what
/// there is to say of the avatar worn that does not stand on Home (`crate::home_character`), quietly beside its name.
/// `kept`: what its heading leaves free at its end. Where that is, by its right edge and its middle, when the section shows.
pub fn section(ui: &mut Ui, cx: &mut Cx, state: &mut State, index: usize, said: Said, kept: f32) -> Option<egui::Pos2> {
    let ctx = ui.ctx().clone();
    let now = anim::time(&ctx);
    let pointed = state.points.take();
    let account = account(cx.snap);
    let pins = cx.snap.settings.home.pinned(&account).to_vec();
    state.ask(ui, cx, &pins);
    state.follow_press(cx.snap, now, |command| cx.ctl.public_avatars(command));
    if state.wanted.is_some() {
        super::super::frame_in(&ctx, 1.0);
    }
    if let Some(left) = state.refused.as_ref().map(|r| REFUSED_FOR - (now - r.at)) {
        if left <= 0.0 {
            state.refused = None;
        } else if left < REFUSED_FOR + 1.0 {
            super::super::frame_in(&ctx, left);
        }
    }
    let signed_out = cx.snap.vrchat_login.presence() == Presence::SignedOut;
    let list = state.list.clone().unwrap_or_default();
    let loading = state.list.is_none();
    // (The one worn is in it: where one is known, its place is there before the list is.)
    let will_be = loading && drawn(cx.snap).is_some();
    if list.is_empty() && !will_be && (signed_out || !cx.snap.vrchat_login.allowed) {
        return None;
    }
    let scope = Scope::of(cx.snap);
    let worn = state.shown_worn(cx.snap).map(str::to_string);
    let mut order = std::mem::take(&mut state.order);
    let cards = ordered(&list, &pins, &mut order);
    state.order = order;

    // As many as fit side by side, the rest on further pages (arrows), never a scroll of its own.
    let width = ui.available_width();
    let fit = (((width + CARD_GAP) / (CARD_MIN_W + CARD_GAP)).floor() as usize).max(1);
    let card_w = ((width - CARD_GAP * (fit as f32 - 1.0)) / fit as f32).min(CARD_MAX_W);
    let pic_h = (card_w * 0.75).round();
    let card_h = pic_h + BODY_H;
    let pages = cards.len().div_ceil(fit).max(1);
    state.page = state.page_of(&cards, worn.as_deref(), fit);
    let refused = state.refused.clone();
    let hint = anim::toggle(&ctx, Id::unique("wearing-hint"), refused.is_some(), Spring::SNAPPY).clamp(0.0, 1.0);
    // Its words, beside Sign in where that helps: on further lines when one is too short for them.
    let sign_in_button = || widgets::Button::new(tr("Sign in to VRChat")).variant(widgets::Variant::Ghost).size(widgets::Size::Sm).id_salt("wearing-sign-in");
    let hint_line = refused.as_ref().map(|r| {
        let button = if r.why.signs_in() { sign_in_button().desired_width(ui) } else { 0.0 };
        let room = width - 22.0 - if button > 0.0 { button + 8.0 } else { 0.0 };
        let galley = ui.painter().layout_job(widgets::pieces_job(&hint_words(r), 12.5, HINT_LINE, [theme::fg(), theme::fg_2()], room, 4));
        (galley, button, room)
    });
    let hint_h = HINT_H + hint_line.as_ref().map_or(0.0, |(galley, ..)| (galley.size().y - HINT_LINE).max(0.0));
    let hint_room = anim::value(&ctx, Id::unique("wearing-hint-room"), if refused.is_some() { hint_h } else { 0.0 }, Spring::SNAPPY).max(0.0);
    let mut asked = None;
    let mut sign_in = false;
    let mut again = false;
    let end_of_head = ui.available_rect_before_wrap().right_top() + vec2(0.0, HEAD_H / 2.0);
    super::super::block(ui, cx, index, HEAD_H + HEAD_GAP + card_h + hint_room, |ui, rect| {
        let p = ui.painter().clone();
        // The heading: Wearing, and which.
        let head = Rect::from_min_size(rect.min, vec2(rect.width() - kept, HEAD_H));
        let title = widgets::text(&p, pos2(head.left(), head.center().y), Align2::LEFT_CENTER, &Txt::new(orbiters_ui::retro::caps(tr_ctx("home", "Wearing")), 19.0).weight(weight::SEMIBOLD).tracking(-0.01));
        let arrows_w = if pages > 1 { 2.0 * 30.0 + 52.0 } else { 0.0 };
        let mut end = title.right() + 14.0;
        let most = head.right() - 14.0 - arrows_w;
        if let Some(name) = cards.iter().find(|(a, _)| worn.as_deref() == Some(a.id.as_str())).map(|(a, _)| a.name.trim()).filter(|n| !n.is_empty()) {
            end = widgets::text_truncated(&p, pos2(end, head.center().y + 1.0), Align2::LEFT_CENTER, &Txt::new(name, 13.5).weight(weight::MEDIUM).color(theme::accent()), most - end).right() + 10.0;
        }
        let mine = cards.iter().position(|(a, _)| worn.as_deref() == Some(a.id.as_str())).filter(|i| cards[*i].0.own);
        match (said, mine) {
            _ if most - end < 90.0 => {}
            (Said::Reading | Said::Looking, _) => {
                let words = if said == Said::Reading { PREPARING } else { LOOKING };
                widgets::text_truncated(&p, pos2(end, head.center().y + 1.0), Align2::LEFT_CENTER, &Txt::new(tr(words), 12.5).color(theme::fg_3()), most - end);
            }
            (Said::Elsewhere(line), _) => {
                if let Some(words) = super::elsewhere_line::words(cx.snap, line) {
                    let press = (line == Line::Not).then(|| super::elsewhere_line::again("wearing-elsewhere-again"));
                    let said_w = widgets::text_size(ui, &Txt::new(&words, 12.5)).x;
                    let full = press.as_ref().map_or(0.0, |b| b.desired_width(ui));
                    // A narrow window: the button is its sign alone rather than what is said cut short.
                    let sign = full > 0.0 && said_w > most - end - full - 10.0;
                    let wide = if sign { 28.0 } else { full };
                    let room = most - end - if wide > 0.0 { wide + 10.0 } else { 0.0 };
                    let r = widgets::text_truncated(&p, pos2(end, head.center().y + 1.0), Align2::LEFT_CENTER, &Txt::new(&words, 12.5).color(theme::fg_3()), room);
                    if let Some(b) = press {
                        let at = Rect::from_min_size(pos2(r.right() + 10.0, head.center().y - 14.0), vec2(wide, 28.0));
                        again = if sign {
                            widgets::activated(&widgets::IconButton::new(icons::ARROW_CLOCKWISE, super::elsewhere_line::AGAIN).size(28.0, 14.0).id_salt("wearing-elsewhere-again").show_at(ui, at))
                        } else {
                            b.show_at(ui, at).clicked()
                        };
                    }
                    if said_w > room {
                        ui.interact(r, Id::unique("wearing-elsewhere"), Sense::hover()).on_hover_text(words);
                    }
                }
            }
            (Said::Nowhere | Said::Unreadable, Some(i)) => {
                let words = tr(if said == Said::Nowhere { NOWHERE } else { UNREADABLE });
                let txt = |color| Txt::new(words, 12.5).color(color);
                let r = Rect::from_center_size(pos2(0.0, head.center().y), vec2(widgets::text_size(ui, &txt(theme::fg_3())).x.min(most - end), 26.0));
                let r = r.translate(vec2(end - r.left(), 0.0));
                let resp = ui.interact(r, Id::unique("wearing-choose-copy"), Sense::click());
                widgets::note_control(&ctx, words, r, true);
                let hover = anim::toggle(&ctx, resp.id.with("hover"), resp.hovered() || resp.has_focus(), Spring::SNAPPY).clamp(0.0, 1.0);
                widgets::text_truncated(&p, pos2(end, head.center().y + 1.0), Align2::LEFT_CENTER, &txt(theme::mix(theme::fg_3(), theme::fg(), hover)), most - end);
                if widgets::activated(&resp) {
                    asked = Some(Asked::Copy(i, r));
                }
                resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(words);
            }
            _ => {}
        }
        if pages > 1 {
            let next = Rect::from_center_size(pos2(head.right() - 15.0, head.center().y), vec2(30.0, 30.0));
            let prev = next.translate(vec2(-34.0, 0.0));
            let at = state.page;
            widgets::text(&p, pos2(prev.left() - 8.0, head.center().y), Align2::RIGHT_CENTER, &Txt::new(format!("{} / {pages}", at + 1), 12.5).color(theme::fg_3()));
            for (r, glyph, label, back) in [(prev, icons::CARET_LEFT, mark("Previous avatars"), true), (next, icons::CARET_RIGHT, mark("More avatars"), false)] {
                let can = if back { at > 0 } else { at + 1 < pages };
                if can {
                    if widgets::activated(&widgets::IconButton::new(glyph, label).size(30.0, 14.0).id_salt(("wearing-page", back)).show_at(ui, r)) {
                        state.page = if back { at - 1 } else { at + 1 };
                        state.follow = None;
                    }
                } else {
                    widgets::icon(&p, r.center(), glyph, 14.0, theme::fg_4());
                }
            }
        }
        let top = head.bottom() + HEAD_GAP;
        let slot = |i: usize| Rect::from_min_size(pos2(rect.left() + i as f32 * (card_w + CARD_GAP), top), vec2(card_w, card_h));
        if loading {
            (0..fit).for_each(|i| stand_in(ui, slot(i), pic_h));
        } else if cards.is_empty() {
            let r = Rect::from_min_size(pos2(rect.left(), top), vec2(rect.width(), card_h));
            paint::stroke_squircle(&p, r.shrink(0.5), theme::squircle(RADIUS), egui::Stroke::new(1.0, theme::white(0.1)));
            widgets::icon(&p, r.center() - vec2(0.0, 14.0), icons::T_SHIRT, 22.0, theme::fg_4());
            widgets::text_truncated(&p, r.center() + vec2(0.0, 14.0), Align2::CENTER_CENTER, &Txt::new(tr(EMPTY), 12.5).color(theme::fg_3()), r.width() - 32.0);
        }
        let first = state.page * fit;
        for (i, (a, pinned)) in cards.iter().enumerate().skip(first).take(fit) {
            // A card pinned or let go of slides to its new place.
            let x = anim::value(&ctx, Id::unique(("wearing-x", state.page, &a.id)), (i - first) as f32, Spring::SNAPPY);
            let r = slot(0).translate(vec2(x * (card_w + CARD_GAP), 0.0));
            let picture = state.picture(cx.ctl, &scope, a, &ctx);
            let worn = worn.as_deref() == Some(a.id.as_str());
            if !worn && !a.gone && (ui.rect_contains_pointer(r) || ui.memory(|m| m.has_focus(Id::unique(("wearing-card", &a.id))))) {
                let since = pointed.as_ref().filter(|p| p.0 == a.id).map_or(now, |p| p.1);
                state.points = Some((a.id.clone(), since));
                if now - since < RESTS_FOR {
                    ctx.request_repaint_after(std::time::Duration::from_secs_f64(RESTS_FOR - (now - since)));
                }
            }
            let press = orbiters_ui::turn::card(ui, Id::unique(("wearing-hangs", &a.id)), r, RADIUS, |ui| card(ui, r, pic_h, a, *pinned, worn, picture));
            if let Some(press) = press {
                asked = Some(match press {
                    Row::Pin(on) => Asked::Pin(i, on),
                    Row::Copy => Asked::Copy(i, r),
                    _ => Asked::Wear(i),
                });
            }
        }
        // Why the last one was not put on.
        if let Some((galley, button, room)) = hint_line.filter(|_| hint > 0.05) {
            let y = rect.bottom() - hint_h * 0.5 + 2.0;
            ui.multiply_opacity(hint);
            let p = ui.painter().clone();
            if button > 0.0 {
                sign_in = sign_in_button().show_at(ui, Rect::from_min_size(pos2(rect.right() - button, y - 14.0), vec2(button, 28.0))).clicked();
            }
            widgets::icon(&p, pos2(rect.left() + 8.0, y), icons::WARNING_CIRCLE, 14.0, theme::WARN);
            let words = galley.text().to_string();
            p.galley(pos2(rect.left() + 22.0, y - galley.size().y * 0.5), galley, theme::fg_2());
            ui.interact(Rect::from_min_size(pos2(rect.left(), y - hint_h * 0.5), vec2(room + 22.0, hint_h)), Id::unique("wearing-refused"), Sense::hover()).on_hover_text(words);
        }
    });
    if again {
        super::elsewhere_line::ask_again(cx);
    }
    if sign_in {
        cx.go = Some(super::super::Go::VrchatAccount);
    }
    match asked {
        Some(Asked::Wear(i)) => {
            let a = cards[i].0.clone();
            if worn.as_deref() != Some(a.id.as_str()) {
                state.press(&a, now);
                ctx.request_repaint();
            } else {
                log_info!("home: the avatar pressed is shown as worn already, nothing is asked"); // i18n: not shown (a log's line)
            }
        }
        Some(Asked::Copy(i, from)) => {
            let a = cards[i].0;
            state.picker = Some(Picker::open(&ctx, &a.id, a.name.trim(), from));
            ctx.request_repaint();
        }
        Some(Asked::Pin(i, on)) => {
            let a = cards[i].0;
            let pin = PinnedAvatar { id: a.id.clone(), name: a.name.clone(), picture: a.picture.clone() };
            let pins = cx.snap.settings.home.with_pin(&account, pin, on);
            cx.ctl.patch_settings(serde_json::json!({ "home": { "pins": pins } }));
            ctx.request_repaint();
        }
        None => {}
    }
    Some(end_of_head)
}

/// One avatar's card; what was asked of it (wear it, or its pin).
fn card(ui: &mut Ui, rect: Rect, pic_h: f32, a: &WornAvatar, pinned: bool, worn: bool, picture: Option<TextureHandle>) -> Option<Row> {
    let ctx = ui.ctx().clone();
    let name = match a.name.trim() {
        "" => tr(UNNAMED),
        name => name,
    };
    let id = Id::unique(("wearing-card", &a.id));
    let resp = ui.interact(rect, id, Sense::click());
    widgets::note_control(&ctx, name, rect, true);
    let hover = anim::toggle(&ctx, id.with("hover"), resp.contains_pointer() && !popup::any_open(&ctx), Spring::SNAPPY).clamp(0.0, 1.0);
    let ring = anim::toggle(&ctx, id.with("worn"), worn, Spring::SNAPPY);
    let p = ui.painter().clone();
    widgets::frame(&p, rect, RADIUS, theme::mix(theme::surface_soft(), theme::surface_strong(), 0.35 + 0.4 * hover));
    let pic = Rect::from_min_size(rect.min, vec2(rect.width(), pic_h));
    let radii = [theme::squircle(RADIUS), theme::squircle(RADIUS), 0.0, 0.0];
    // One that can no longer be worn stands back.
    let back = if a.gone { 0.35 } else { 1.0 };
    match picture {
        Some(t) => paint::squircle_texture(&p, pic, radii, t.id(), super::super::launcher::cover_uv(t.size_vec2(), pic.size()), Color32::WHITE.gamma_multiply(back)),
        None => {
            let c = widgets::name_color(if a.name.trim().is_empty() { &a.id } else { name });
            paint::fill_convex(&p, &paint::squircle_points_corners(pic, radii), |at| {
                let t = ((at.x - pic.left()) / pic.width() + (at.y - pic.top()) / pic.height()) * 0.5;
                theme::mix(theme::alpha(c, 0.32 * back), theme::ink_800(), t.clamp(0.0, 1.0))
            });
            widgets::icon(&p, pic.center(), icons::PERSON, 28.0, theme::alpha(theme::fg(), 0.55 * back));
        }
    }
    if a.gone {
        p.circle_filled(pic.center(), 15.0, theme::black(0.55));
        widgets::icon(&p, pic.center(), icons::PROHIBIT, 17.0, theme::fg());
    }
    if ring > 0.01 {
        let c = pos2(pic.right() - 15.0, pic.top() + 15.0);
        p.circle_filled(c, 9.5 * ring, theme::accent());
        widgets::icon(&p, c, icons::CHECK, 11.5 * ring, theme::on_accent());
    }
    let color = if a.gone { theme::fg_4() } else { theme::fg() };
    widgets::text_truncated(&p, pos2(rect.left() + 11.0, pic.bottom() + BODY_H * 0.5), Align2::LEFT_CENTER, &Txt::new(name, 12.5).weight(weight::MEDIUM).color(color), rect.width() - 22.0);
    if ring > 0.01 {
        paint::stroke_squircle(&p, rect.expand(3.0), theme::squircle(RADIUS + 3.0), egui::Stroke::new(2.0, theme::alpha(theme::accent(), ring)));
    } else if hover > 0.01 {
        paint::stroke_squircle(&p, rect, theme::squircle(RADIUS), egui::Stroke::new(1.0, theme::white(0.08 * hover)));
    }
    let mut out = None;
    // The pin: small while it is pinned, a button under the pointer.
    let at = Rect::from_center_size(pic.min + vec2(16.0, 16.0), vec2(24.0, 24.0));
    if hover > 0.01 {
        let (glyph, label) = if pinned { (icons::PUSH_PIN_SLASH, UNPIN) } else { (icons::PUSH_PIN, PIN) };
        let mut over = ui.new_child(egui::UiBuilder::new().max_rect(at).id_salt(("wearing-pin", &a.id)));
        over.multiply_opacity(hover);
        if widgets::activated(&widgets::IconButton::new(glyph, label).size(24.0, 12.5).backdrop(theme::black(0.55)).id_salt("pin").show_at(&mut over, at)) {
            out = Some(Row::Pin(!pinned));
        }
    } else if pinned {
        p.circle_filled(at.center(), 9.5, theme::black(0.55));
        widgets::icon_fill(&p, at.center(), icons::PUSH_PIN, 11.0, theme::fg());
    }
    if out.is_none() && widgets::pressed_fresh(&resp) && !popup::any_open(&ctx) {
        out = Some(Row::Wear);
    }
    let rows = || {
        let mut rows = Vec::new();
        if !worn {
            rows.push(Row::Wear);
        }
        rows.push(Row::Pin(!pinned));
        if a.own {
            rows.push(Row::Copy);
        }
        if !a.name.trim().is_empty() {
            rows.push(Row::Name);
        }
        rows.push(Row::Id);
        rows
    };
    match popup::context_menu(ui, &resp, "wearing", rows, |row| row.item()) {
        Some(Row::Name) => copied(&ctx, a.name.trim(), tr("Name copied")),
        Some(Row::Id) => copied(&ctx, &a.id, tr("ID copied")),
        Some(row) => out = Some(row),
        None => {}
    }
    let tip = if a.gone { format!("{name}\n{}", tr(GONE)) } else { name.to_string() };
    resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tip);
    out
}

fn copied(ctx: &egui::Context, text: &str, said: &str) {
    ctx.copy_text(text.to_string());
    orbiters_ui::toast::post(ctx, orbiters_ui::toast::Kind::Success, said);
}

/// A card's place while the list is being read.
fn stand_in(ui: &Ui, rect: Rect, pic_h: f32) {
    let p = ui.painter();
    let t = anim::working(ui.ctx()) as f32;
    let shimmer = 0.5 + 0.5 * (t * 2.4).sin();
    widgets::frame(p, rect, RADIUS, theme::mix(theme::surface_soft(), theme::surface_strong(), 0.2 + 0.15 * shimmer));
    p.rect_filled(Rect::from_min_size(pos2(rect.left() + 11.0, rect.top() + pic_h + 12.0), vec2(rect.width() * 0.6, 10.0)), theme::radius(5.0), theme::white(0.06));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parts::public_avatars::Wears;
    use crate::controller::avatar_gun::{Card, Hint, NotWorn};

    fn id(n: usize) -> String {
        format!("avtr_00000000-0000-4000-8000-{n:012}")
    }
    fn avatar(n: usize) -> WornAvatar {
        WornAvatar { id: id(n), name: format!("Avatar {n}"), at: 100 - n as i64, known: true, ..Default::default() }
    }
    fn pin(n: usize) -> PinnedAvatar {
        PinnedAvatar { id: id(n), ..Default::default() }
    }
    fn names(cards: &[(&WornAvatar, bool)]) -> Vec<(usize, bool)> {
        cards.iter().map(|(a, p)| (a.id[a.id.len() - 3..].parse().unwrap(), *p)).collect()
    }

    /// The pinned first, in the order pinned; then the newest. Wearing another moves nothing while Home shows; an avatar that was
    /// not there comes in front of the others.
    #[test]
    fn the_pinned_come_first_then_the_newest_and_the_order_stands_still() {
        let mut list: Vec<WornAvatar> = (1..=5).map(avatar).collect();
        let mut order = Vec::new();
        assert_eq!(names(&ordered(&list, &[pin(4), pin(2)], &mut order)), [(4, true), (2, true), (1, false), (3, false), (5, false)]);
        // 5 was put on: the service lists it first now.
        list.rotate_right(1);
        assert_eq!(names(&ordered(&list, &[pin(4), pin(2)], &mut order)), [(4, true), (2, true), (1, false), (3, false), (5, false)]);
        assert_eq!(names(&ordered(&list, &[pin(2)], &mut order)), [(2, true), (1, false), (3, false), (4, false), (5, false)], "let go of: back to its own place");
        list.insert(0, avatar(9));
        assert_eq!(names(&ordered(&list, &[], &mut order))[0], (9, false));
        assert_eq!(names(&ordered(&list, &[], &mut Vec::new())), [(9, false), (5, false), (1, false), (2, false), (3, false), (4, false)], "Home come back to: the newest first");
    }

    /// The card pressed stays in view: put first by the service, moved by a pin, or with more cards on a page. The arrows let go of
    /// it, and another avatar put on elsewhere takes its place.
    #[test]
    fn the_card_chosen_stays_in_view() {
        let mut list: Vec<WornAvatar> = (1..=9).map(avatar).collect();
        let (mut s, mut order) = (State::default(), Vec::new());
        let page = |s: &mut State, list: &[WornAvatar], order: &mut Vec<String>, pins: &[PinnedAvatar], worn: usize, fit: usize| {
            let cards = ordered(list, pins, order);
            s.page = s.page_of(&cards, Some(&id(worn)), fit);
            let shows = cards.iter().skip(s.page * fit).take(fit).any(|(a, _)| a.id == id(worn));
            (s.page, shows)
        };
        assert_eq!(page(&mut s, &list, &mut order, &[], 1, 3), (0, true));
        // The third page, by the arrows; an avatar there pressed.
        (s.page, s.follow) = (2, None);
        assert_eq!(page(&mut s, &list, &mut order, &[], 1, 3), (2, false));
        s.press(&avatar(8), 0.0);
        assert_eq!(page(&mut s, &list, &mut order, &[], 8, 3), (2, true));
        list.rotate_right(2);
        order.clear();
        assert_eq!(page(&mut s, &list, &mut order, &[], 8, 3), (0, true), "listed anew, newest first");
        for (pins, fit) in [(vec![pin(1), pin(2), pin(3), pin(4)], 3), (vec![pin(8)], 3), (vec![], 2), (vec![], 7)] {
            assert!(page(&mut s, &list, &mut order, &pins, 8, fit).1, "{fit}");
        }
        // In the game.
        assert!(page(&mut s, &list, &mut order, &[], 6, 3).1);
        // Looked through again: nothing pulls it back.
        (s.page, s.follow) = (0, None);
        assert_eq!(page(&mut s, &list, &mut order, &[], 6, 3).0, 0);
    }

    /// What Home showed last is there until the service answers, whose order then counts; another account's is not.
    #[test]
    fn it_begins_with_what_home_showed_last() {
        let seen = |account: &str| super::super::seen::Seen { account: account.into(), worn: (1..=3).map(avatar).collect(), here: vec![(id(2), "p".into(), 1)], stood: None };
        let mut s = State { whose: "usr_a".into(), ..State::default() };
        for not in [None, Some(seen("usr_b")), Some(seen("")), Some(super::super::seen::Seen { worn: vec![], ..seen("usr_a") })] {
            s.begin(not);
            assert!(s.list.is_none() && !s.from_before);
        }
        s.begin(Some(seen("usr_a")));
        assert!(s.list.as_ref().unwrap().len() == 3 && s.here.contains_key(&id(2)) && s.from_before);
    }

    /// Pins are each account's own, in the order pinned, each once.
    #[test]
    fn pins_are_kept_by_account() {
        let mut home = orbiters_core::settings::HomeSettings::default();
        for (who, n, on) in [("usr_a", 1, true), ("usr_a", 2, true), ("usr_a", 1, true), ("usr_b", 3, true)] {
            home.pins = home.with_pin(who, pin(n), on);
        }
        assert_eq!(home.pinned("usr_a"), [pin(1), pin(2)]);
        assert_eq!(home.pinned("usr_b"), [pin(3)]);
        home.pins = home.with_pin("usr_b", pin(3), false);
        assert!(home.pinned("usr_b").is_empty() && home.pins.len() == 1);
        // They go to the service as a patch of the settings, whole.
        let settings = orbiters_core::settings::Settings::default();
        let (settings, left_out) = settings.patched(&serde_json::json!({ "home": { "pins": home.pins } }));
        assert_eq!((settings.home.pinned("usr_a").len(), left_out.len()), (2, 0));
    }

    fn equip(n: usize, serial: u64, state: EquipState) -> Option<Equip> {
        Some(Equip { id: id(n), name: String::new(), state, serial, previous: None, undo_of: None, account: None })
    }

    /// A press shows at once; the service's refusal gives the mark back to the avatar worn, with why, and the card says it can no
    /// longer be worn only when VRChat said so. A second press goes at once, and takes the first one's place.
    #[test]
    fn a_press_shows_at_once_and_goes_back_when_vrchat_refuses() {
        let mut snap = Snapshot::new(Default::default());
        snap.public_avatars.wears = Some(Wears { user: None, avatar: id(1) });
        let mut s = State { list: Some((1..=3).map(avatar).collect()), ..State::default() };
        let mut sent = Vec::new();
        assert_eq!(s.shown_worn(&snap), Some(id(1).as_str()));
        s.press(&avatar(2), 0.0);
        assert_eq!(s.shown_worn(&snap), Some(id(2).as_str()), "at once");
        // One of Public Avatars' is on its way: this one goes all the same.
        snap.public_avatars.equip = equip(7, 4, EquipState::Busy);
        s.follow_press(&snap, 0.1, |c| sent.push(c));
        assert_eq!(sent.len(), 1);
        assert_eq!(s.shown_worn(&snap), Some(id(2).as_str()));
        snap.public_avatars.equip = equip(7, 4, EquipState::Failed(Why::DidNotFollow));
        s.follow_press(&snap, 0.3, |c| sent.push(c));
        assert!(s.wanted.is_some() && sent.len() == 1, "the older press's failure is not this one's");
        snap.public_avatars.equip = equip(2, 5, EquipState::Failed(Why::NotAllowed));
        s.follow_press(&snap, 0.4, |c| sent.push(c));
        assert_eq!(s.shown_worn(&snap), Some(id(1).as_str()), "back to the one worn");
        assert_eq!(s.refused.as_ref().map(|r| r.why.clone()), Some(Why::NotAllowed));
        assert!(s.list.as_ref().unwrap()[1].gone);
        // Another, which VRChat did not switch to: nothing says it cannot be worn.
        s.press(&avatar(3), 1.0);
        assert!(s.refused.is_none());
        s.follow_press(&snap, 1.1, |c| sent.push(c));
        snap.public_avatars.equip = equip(3, 6, EquipState::Failed(Why::DidNotFollow));
        s.follow_press(&snap, 1.2, |c| sent.push(c));
        assert!(!s.list.as_ref().unwrap()[2].gone && s.refused.is_some());
        // Nor over OSC alone, with no sign-in: nothing is known of the avatar.
        for (n, why) in [Why::NotFollowedByOsc { heard: true, sign_in: true }, Why::OscOff(crate::osc_off::OscOff::Vrchat)].into_iter().enumerate() {
            let mut s = State { list: Some((1..=3).map(avatar).collect()), ..State::default() };
            s.press(&avatar(3), 1.0);
            s.follow_press(&snap, 1.1, |_| {});
            let mut snap = snap.clone();
            snap.public_avatars.equip = equip(3, 7 + n as u64, EquipState::Failed(why.clone()));
            s.follow_press(&snap, 1.2, |_| {});
            assert!(!s.list.as_ref().unwrap()[2].gone && s.refused.as_ref().is_some_and(|r| r.why == why));
            // It came after all: nothing says it did not.
            (snap.vrchat.running, snap.n4n0.avatar_id) = (true, Some(id(3)));
            s.follow_press(&snap, 1.3, |_| {});
            assert!(s.refused.is_none());
        }
        // The card says why: the line under the cards does not say it a second time.
        let kind = CardKind::NotWorn(NotWorn { why: String::new(), worn: String::new(), helps: None });
        snap.avatar_gun.card = Some(Card { id: 1, kind, from: String::new(), avatar_id: id(3), avatar: String::new(), thumbnail: String::new(), until_ms: 1, for_ms: 1, hint: Hint::None });
        s.follow_press(&snap, 1.3, |_| {});
        assert!(s.refused.is_none());
        // Taken: the mark stays on it while the state follows.
        s.press(&avatar(3), 2.0);
        s.follow_press(&snap, 2.1, |c| sent.push(c));
        snap.public_avatars.equip = equip(3, 7, EquipState::Chosen);
        s.follow_press(&snap, 2.2, |c| sent.push(c));
        assert_eq!(s.shown_worn(&snap), Some(id(3).as_str()));
        snap.public_avatars.wears = Some(Wears { user: None, avatar: id(3) });
        s.follow_press(&snap, 2.3, |c| sent.push(c));
        assert!(s.wanted.is_none() && s.shown_worn(&snap) == Some(id(3).as_str()));
        assert_eq!(sent.len(), 3);
    }

    /// Two pressed one after the other: the last one is shown, whatever is still said of the first; one pressed on another page since is
    /// shown instead of it.
    #[test]
    fn the_last_one_pressed_is_shown() {
        let mut snap = Snapshot::new(Default::default());
        snap.public_avatars.wears = Some(Wears { user: None, avatar: id(1) });
        let mut s = State { list: Some((1..=4).map(avatar).collect()), ..State::default() };
        let mut sent = 0;
        s.press(&avatar(2), 0.0);
        s.follow_press(&snap, 0.0, |_| sent += 1);
        s.press(&avatar(3), 0.1);
        s.follow_press(&snap, 0.1, |_| sent += 1);
        snap.public_avatars.equip = equip(2, 1, EquipState::Busy);
        s.follow_press(&snap, 0.2, |_| sent += 1);
        assert_eq!((s.shown_worn(&snap), sent), (Some(id(3).as_str()), 2), "the first one's word came late");
        snap.public_avatars.equip = equip(3, 2, EquipState::Busy);
        s.follow_press(&snap, 0.3, |_| sent += 1);
        assert_eq!(s.pressed().map(|p| p.0), Some(id(3)));
        snap.public_avatars.equip = equip(4, 3, EquipState::Busy);
        s.follow_press(&snap, 0.4, |_| sent += 1);
        assert_eq!((s.shown_worn(&snap), s.pressed().is_none(), sent), (Some(id(4).as_str()), true, 2));
        snap.public_avatars.equip = equip(4, 3, EquipState::Failed(Why::DidNotFollow));
        assert_eq!(s.shown_worn(&snap), Some(id(1).as_str()));
    }

    #[test]
    fn every_refusal_is_said_without_the_equip_button() {
        for why in [Why::Gated, Why::SignIn, Why::Elsewhere, Why::Checking, Why::NotRunning, Why::NotLoaded, Why::OtherAccount, Why::Capturing, Why::NotPublic, Why::DidNotFollow, Why::NotAllowed, Why::NoPcBuild, Why::RateLimited { seconds: 4 }, Why::NotFollowedByOsc { heard: true, sign_in: true }, Why::NotFollowedByOsc { heard: false, sign_in: false }, Why::OscOff(crate::osc_off::OscOff::Vrchat), Why::Failed("x".into())] {
            let words = why.says_short();
            assert!(!words.is_empty() && !words.to_lowercase().contains("equip"), "{words}");
        }
    }
}
