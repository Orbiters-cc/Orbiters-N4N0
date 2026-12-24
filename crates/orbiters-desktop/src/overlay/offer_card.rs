//! A 3D picture just taken, and its shares (batch 1201 B round 2, Enzo after testing in VR: "When taking a world 3D picture, it would be
//! nice if there was a button appearing right after the picture is taken to share it publicly or with friends").
//!
//! Right after a 3D picture, the service offers it for sharing ([`crate::controller::explorer::Offer`]). With VRChat's camera open,
//! the camera's own tools say so in their share row (`overlay/orbit/panels/share_sheet.rs`). This card says the same where those
//! tools are not: on the band before the eyes in a headset (where "No 3D picture of this world yet" shows,
//! [`crate::overlay::floating`]) and in the bottom right corner of VRChat's window in desktop mode ([`crate::overlay::orbit::desk_notice`]),
//! never over a menu. It is one card, the same face everywhere:
//! - its first line: where the picture stands (saved, its 3D view being made and how far, ready), and its cross (put away);
//! - two buttons: **Share with friends…** (in a headset N4N0's menu opens on its friends to choose; on a screen the window's own
//!   share dialog) and **Share publicly** (the world's public 3D picture: the same Photos & captures job, the same first time's
//!   question, the same rules as beside the camera);
//! - under them, what sharing publicly means, in one line.
//!
//! Nothing is published without the press on Share publicly (and, the first time, on its Yes). A share pressed before the picture's 3D
//! view is made waits for it, and the card says so ("Shares when ready"), with Cancel on that very button. It stays
//! while it is pointed at ([`crate::controller::explorer::Command::OfferPointed`]) and while a share runs.

use crate::controller::explorer::{self as ex, Command, Offer, Step};
use crate::overlay::orbit::panels::share_sheet::{ASK_PUBLIC, CANCEL, EXPLICIT, SHARE_PUBLICLY, NOTHING_LEFT, NOW_COST, SHARE_PUBLICLY_WHY, SHARING, YES_PUBLIC};
use egui::{pos2, vec2, Align2, Color32, Painter, Pos2, Rect, Vec2};
use orbiters_i18n::{mark, tr, tr_ctx};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::{icons, widgets};

pub const SHARE_WITH_FRIENDS: &str = mark("Share with friends…");
/// A share pressed before the 3D view was made, on its button (N4N0's menu says it so too).
pub const WHEN_READY: &str = mark("Shares when ready");
pub const NOT_SHARED: &str = mark("Not shared: try again");
pub const SHARED_PUBLICLY: &str = mark("Shared publicly");

/// The first choice right after a capture, while another of the person's computers can make its 3D view: the game is not slowed (batch 1236).
const ON_ANOTHER: &str = mark("Make it on");
const HERE_NOW: &str = mark("Now, on this one");
const AFTER_VR: &str = mark("When I leave VR");
const KEEPS_FPS: &str = mark("Made there, your game keeps its FPS.");
const SENT_LATER: &str = mark("It goes there once your capture is over.");
const SHARE: &str = mark("Share…");

/// Where the 3D view of the picture on the card can be made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Making {
    /// The other computer: its id and its name.
    pub device: String,
    pub computer: String,
    /// In a headset: "When I leave VR" too.
    pub vr: bool,
    /// It goes there only once the capture being taken is over.
    pub held: bool,
}

/// What the card shows: the offer, and whether the first time's question is up on it.
#[derive(Clone, Debug, PartialEq)]
pub struct OfferCard {
    pub offer: Offer,
    /// Sharing publicly asks first (the settings say it was never confirmed).
    pub asks_first: bool,
    /// That question is up now.
    pub confirming: bool,
    /// Where its 3D view is made, asked in the shares' place until that is chosen; none without another computer able to.
    pub make: Option<Making>,
    /// Another computer makes it: where and how far, on its first line.
    pub away: Option<String>,
    /// A game runs here: a share, whose files are made on this computer first, may cost it FPS.
    pub costs: bool,
}

/// Its parts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    Friends,
    Public,
    /// The cross: put away.
    Close,
    /// "Don't ask again" (batch 1235): its own row, at the foot.
    Off,
    /// The question's two buttons.
    No,
    Yes,
    /// Its 3D view on the other computer, here now, or once they leave VR; and its shares, in their place (batch 1236).
    There,
    Here,
    Later,
    Shares,
}

/// Its size in its units (points on a screen, scaled in a headset and over VRChat's window).
pub const CARD: Vec2 = vec2(340.0, 166.0);
const RADIUS: f32 = 16.0;
const PAD: f32 = 14.0;
const CLOSE_W: f32 = 48.0;
const ROW_TOP: f32 = 46.0;
const ROW_H: f32 = 50.0;
/// "Don't ask again"'s row, a laser's height, and its pill in it.
const OFF_TOP: f32 = 122.0;
const OFF_W: f32 = 230.0;
const GAP: f32 = 8.0;

/// What a press asks.
#[derive(Clone, Debug, PartialEq)]
pub enum Press {
    /// A command for the service.
    Explorer(Command),
    /// The first time's question comes up, or goes.
    Ask(bool),
    /// Its friends to choose (where that is: N4N0's menu in a headset, the window's dialog on a screen), for the picture of this folder.
    Friends(String),
    /// Its 3D view made there, in the picture's folder; its shares come up then.
    Make(String, To),
    /// Its shares in place of where it is made.
    Shares,
}

/// Where a press sends the 3D view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum To {
    On(String),
    Here,
    AfterVr,
}

/// Asks the service for it.
pub fn make(backend: &crate::backend::Ctl, key: String, to: To) {
    let dir = std::path::PathBuf::from(key);
    match to {
        To::On(device) => backend.reconstruct_on(dir, Some(device)),
        To::Here => backend.reconstruct_when(dir, crate::state::MakeWhen::Now),
        To::AfterVr => backend.reconstruct_when(dir, crate::state::MakeWhen::AfterVr),
    }
}

/// The picture whose shares are up on the desktop's corner card in place of where its 3D view is made.
static DESK_SHARES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[cfg_attr(not(windows), allow(dead_code))]
pub fn desk_share(offer: u64) {
    DESK_SHARES.store(offer, std::sync::atomic::Ordering::Relaxed);
}

#[cfg_attr(not(windows), allow(dead_code))]
pub fn desk_sharing() -> Option<u64> {
    Some(DESK_SHARES.load(std::sync::atomic::Ordering::Relaxed)).filter(|id| *id != 0)
}

/// The picture whose first time's question is up on the desktop's corner card (its one card, on the desktop's own thread): none is 0.
static DESK_ASKING: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The desktop's corner card: the question up for picture `offer`, or none.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn desk_ask(offer: Option<u64>) {
    DESK_ASKING.store(offer.unwrap_or(0), std::sync::atomic::Ordering::Relaxed);
}

/// The picture whose question is up on the desktop's corner card.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn desk_asking() -> Option<u64> {
    Some(DESK_ASKING.load(std::sync::atomic::Ordering::Relaxed)).filter(|id| *id != 0)
}

/// Whether VRChat's camera has its share row up, in which case this card does not show: its tools are on and the camera is open.
pub fn camera_row_up(snap: &crate::state::Snapshot) -> bool {
    snap.settings.orbit.camera_tiles && snap.camera_open_said == Some(true)
}

/// Whether how the picture is shared was already decided: a share asked for (going, done, failed, waiting for its 3D view), with friends or publicly.
pub fn decided(offer: &Offer) -> bool {
    !matches!(offer.public, Step::Idle) || !matches!(offer.people, Step::Idle)
}

/// The card wanted now, from what the service says: a picture just taken, not shown by the camera's row. `up`: the picture whose card is
/// up there now.
///
/// The card comes up only for a picture whose sharing is not decided yet (Enzo, batch 1205: shared from the camera's row, then the camera
/// closed, "Its 3D view is next in line … Shares when ready" popped up in the world: "It's useless and annoying, please remove it"). A
/// card already up stays while a share pressed on it goes, as before: that is the answer to its own press.
///
/// `shares`: the picture whose shares were asked for, or whose 3D view was sent somewhere, on this card: it no longer asks where.
pub fn wanted(snap: &crate::state::Snapshot, confirming: Option<u64>, up: Option<u64>, shares: Option<u64>) -> Option<OfferCard> {
    let offer = snap.explorer.offer.clone().filter(|o| o.fresh && o.until_ms > ex::now_ms())?;
    // Not over VRChat's camera row, and never during a load (batch 1201 B round 3: what is said in a world waits for the arrival).
    if camera_row_up(snap) || ex::loading(snap) {
        return None;
    }
    // "Don't ask again" (batch 1235): it says for a moment where to turn it back on; then no card for any picture.
    if offer.off_until_ms > 0 {
        return (offer.off_until_ms > ex::now_ms()).then_some(OfferCard { confirming: false, asks_first: false, make: None, away: None, costs: false, offer });
    }
    if !snap.settings.explorer.capture_offers {
        return None;
    }
    if decided(&offer) && up != Some(offer.id) {
        return None;
    }
    let asks_first = !snap.settings.explorer.public_confirmed;
    let dir = std::path::Path::new(&offer.key);
    let away = snap.away(dir).map(|a| a.short());
    let open = shares != Some(offer.id) && away.is_none() && !decided(&offer) && can_move(offer.stage);
    let make = open.then(|| snap.helpers(dir).into_iter().next()).flatten().map(|(device, _)| Making { computer: snap.computer_name(&device), device, vr: snap.steamvr.running && !snap.n4n0.desktop_mode, held: snap.sends_later() });
    Some(OfferCard { confirming: confirming == Some(offer.id) && asks_first, asks_first, make, away, costs: snap.share_costs(), offer })
}

/// Whether its 3D view is still worth sending elsewhere: not made, nor half made here.
pub fn can_move(stage: ex::OfferStage) -> bool {
    match stage {
        ex::OfferStage::Ready => false,
        ex::OfferStage::Reconstructing(Some(done)) => done < 0.5,
        ex::OfferStage::Saved | ex::OfferStage::Reconstructing(None) => true,
    }
}

/// The three ways' places: the other computer first and widest.
fn ways(vr: bool) -> Vec<(Part, Rect)> {
    let widths: &[(Part, f32)] = if vr { &[(Part::There, 138.0), (Part::Here, 74.0), (Part::Later, 84.0)] } else { &[(Part::There, 180.0), (Part::Here, 124.0)] };
    let mut x = PAD;
    widths
        .iter()
        .map(|&(part, w)| {
            let rect = Rect::from_min_size(pos2(x, ROW_TOP), vec2(w, ROW_H));
            x += w + GAP;
            (part, rect)
        })
        .collect()
}

/// Its parts' places, in its units from its top left, the last found first.
pub fn parts(card: &OfferCard) -> Vec<(Part, Rect)> {
    let close = Rect::from_min_size(pos2(CARD.x - CLOSE_W, 0.0), vec2(CLOSE_W, ROW_TOP - 2.0));
    let half = (CARD.x - PAD * 2.0 - GAP) / 2.0;
    let left = Rect::from_min_size(pos2(PAD, ROW_TOP), vec2(half, ROW_H));
    let right = Rect::from_min_size(pos2(PAD + half + GAP, ROW_TOP), vec2(half, ROW_H));
    let mut out = Vec::new();
    // Turned off: a press anywhere closes it.
    if card.offer.off_until_ms > 0 {
        return vec![(Part::Close, Rect::from_min_size(Pos2::ZERO, CARD))];
    }
    // Not beside the question: there it would read as "share without asking".
    if !card.confirming {
        out.push((Part::Off, Rect::from_min_size(pos2(0.0, OFF_TOP), vec2(OFF_W, CARD.y - OFF_TOP))));
    }
    if let (Some(make), false) = (&card.make, card.confirming) {
        out.push((Part::Shares, Rect::from_min_max(pos2(OFF_W, OFF_TOP), CARD.to_pos2())));
        out.extend(ways(make.vr));
    } else if card.confirming {
        let no = Rect::from_min_size(pos2(PAD, ROW_TOP), vec2(110.0, ROW_H));
        out.push((Part::No, no));
        out.push((Part::Yes, Rect::from_min_max(pos2(no.right() + GAP, ROW_TOP), pos2(CARD.x - PAD, ROW_TOP + ROW_H))));
    } else {
        if pressable(&card.offer.people) {
            out.push((Part::Friends, left));
        }
        if pressable(&card.offer.public) {
            out.push((Part::Public, right));
        }
    }
    // Put away while nothing runs (a share on its way finishes, and says how it went).
    if !card.offer.busy() || matches!((&card.offer.public, &card.offer.people), (Step::Busy { making: true, .. }, _) | (_, Step::Busy { making: true, .. })) {
        out.push((Part::Close, close));
    }
    out
}

/// A slot takes a press: to share, to try again, or to call off a share that waits for the 3D view.
fn pressable(step: &Step) -> bool {
    matches!(step, Step::Idle | Step::Failed(_) | Step::Busy { making: true, .. })
}

/// The part at `p`, in its units.
pub fn part_at(card: &OfferCard, p: Pos2) -> Option<Part> {
    parts(card).into_iter().rev().find(|(_, r)| r.contains(p)).map(|(part, _)| part)
}

/// The part at `uv` (0 to 1 over the card's picture).
pub fn part_at_uv(card: &OfferCard, uv: [f32; 2]) -> Option<Part> {
    part_at(card, pos2(uv[0] * CARD.x, uv[1] * CARD.y))
}

/// What a press on `part` asks. Share publicly asks first the first time (its Yes is the press that shares); a slot waiting for the
/// 3D view calls it off; a failed one tries again.
pub fn press(card: &OfferCard, part: Part) -> Option<Press> {
    let o = &card.offer;
    Some(match part {
        Part::Close => Press::Explorer(Command::OfferDismiss { offer: o.id }),
        Part::Off => Press::Explorer(Command::OfferOff { offer: o.id }),
        Part::Friends => match o.people {
            Step::Busy { making: true, .. } => Press::Explorer(Command::ShareCancel { offer: o.id, public: false }),
            _ => Press::Friends(o.key.clone()),
        },
        Part::Public => match o.public {
            Step::Busy { making: true, .. } => Press::Explorer(Command::ShareCancel { offer: o.id, public: true }),
            _ if card.asks_first => Press::Ask(true),
            _ => Press::Explorer(Command::SharePublic { offer: o.id, confirmed: false }),
        },
        Part::No => Press::Ask(false),
        Part::There => Press::Make(o.key.clone(), To::On(card.make.as_ref()?.device.clone())),
        Part::Here => Press::Make(o.key.clone(), To::Here),
        Part::Later => Press::Make(o.key.clone(), To::AfterVr),
        Part::Shares => Press::Shares,
        Part::Yes => Press::Explorer(Command::SharePublic { offer: o.id, confirmed: true }),
    })
}

/// How far a share has gone, in words, while it is not a button.
fn step_words(step: &Step, public: bool) -> Option<(&'static str, String, Color32)> {
    Some(match step {
        Step::Idle => return None,
        Step::Busy { making: true, .. } => (icons::HOURGLASS_MEDIUM, short(WHEN_READY).into(), theme::INDIGO),
        Step::Busy { sent: Some(k), .. } => (icons::CIRCLE_NOTCH, orbiters_i18n::tr!("Sending {percent}", percent = orbiters_ui::format::percent(*k as f64, 1.0)), theme::INDIGO),
        Step::Busy { .. } => (icons::CIRCLE_NOTCH, tr(SHARING).into(), theme::INDIGO),
        Step::Done(_) if public => (icons::CHECK_CIRCLE, tr(SHARED_PUBLICLY).into(), theme::mix(theme::accent(), theme::fg(), 0.2)),
        Step::Done(done) => (icons::CHECK_CIRCLE, orbiters_i18n::tr_n("Shared with {count} friend", "Shared with {count} friends", done.people as u64), theme::mix(theme::accent(), theme::fg(), 0.2)),
        Step::Failed(_) => (icons::WARNING, tr(NOT_SHARED).into(), theme::WARN),
        Step::Limited => (icons::WARNING, tr(ex::LIMIT_TITLE).into(), theme::WARN),
        Step::Explicit => (icons::WARNING, tr(EXPLICIT).into(), theme::WARN),
    })
}

/// The line under the buttons: what sending its 3D view elsewhere keeps, what a share may cost the game, else what sharing publicly means.
fn under(card: &OfferCard) -> &'static str {
    match &card.make {
        Some(make) if make.held => SENT_LATER,
        Some(_) => KEEPS_FPS,
        // The first public share asks, and says what public means.
        None if card.costs && (pressable(&card.offer.public) || pressable(&card.offer.people)) => NOW_COST,
        None => SHARE_PUBLICLY_WHY,
    }
}

/// Words of the card's own where the text's usual translation is too long for its place here (the catalogs' context "share card").
fn short(words: &str) -> &str {
    tr_ctx("share card", words)
}

/// What sharing it publicly would earn, for the line on its button.
fn earns(offer: &Offer) -> Option<String> {
    match offer.would_earn? {
        points if points <= 0.0 => Some(short(NOTHING_LEFT).into()),
        points if points != 1.0 => Some(orbiters_i18n::fill(short(mark("+{points} Explorer points")), &[("points", &orbiters_ui::format::points(points))])),
        _ => crate::overlay::orbit::panels::share_sheet::would_earn_words(offer),
    }
}

/// Words at the largest of `sizes` that fits `room`, else the smallest cut.
fn sized(p: &Painter, words: &str, sizes: &[f32], room: f32) -> f32 {
    crate::mismatch::fitting(p, words, sizes, room)
}

/// The card at `at` (its top left), `s` pixels a unit: a see-through dark ground with no frame (nothing floating has one), its line,
/// its cross, its two buttons, the line under them. `ground`: how dark its ground is; `hover`: the part a laser or the pointer is on.
pub fn paint(p: &Painter, at: Pos2, s: f32, ground: f32, card: &OfferCard, hover: Option<Part>) {
    let u = |x: f32, y: f32| at + vec2(x, y) * s;
    let ur = |r: Rect| Rect::from_min_max(u(r.min.x, r.min.y), u(r.max.x, r.max.y));
    let whole = Rect::from_min_size(at, CARD * s);
    p.rect_filled(whole, RADIUS * s, theme::alpha(theme::ink_950(), if hover.is_some() { (ground + 0.14).min(0.96) } else { ground }));
    if card.offer.off_until_ms > 0 {
        return paint_said(p, at, s, hover);
    }
    let placed = parts(card);
    let rect_of = |part: Part| placed.iter().find(|(p, _)| *p == part).map(|(_, r)| ur(*r));
    // Its first line: where the picture stands, or the first time's question.
    let line_room = (CARD.x - CLOSE_W - PAD - 4.0) * s;
    if card.confirming {
        // A small, quiet line over the two buttons (Enzo, batch 1205: what sharing publicly means, said calmly).
        let job = Txt::new(tr(ASK_PUBLIC), 11.0 * s).weight(weight::MEDIUM).color(theme::fg_2()).line_height(14.0 * s).job(line_room);
        let galley = p.layout_job(job);
        let top = ((ROW_TOP - 4.0) * s - galley.size().y).max(0.0) / 2.0;
        p.with_clip_rect(Rect::from_min_size(u(PAD, 4.0), vec2(line_room, 36.0 * s))).galley(at + vec2(PAD * s, top.max(4.0 * s)), galley, theme::fg_2());
    } else {
        let words = card.away.clone().unwrap_or_else(|| ex::stage_words(card.offer.stage));
        widgets::icon(p, u(PAD + 8.0, 22.0), icons::CUBE, 16.0 * s, theme::accent());
        let size = sized(p, &words, &[15.0 * s, 14.0 * s, 13.0 * s, 12.0 * s], line_room - 24.0 * s);
        widgets::text_truncated(p, u(PAD + 22.0, 22.0), Align2::LEFT_CENTER, &Txt::new(&words, size).weight(weight::SEMIBOLD).color(theme::fg()), line_room - 22.0 * s);
        if let ex::OfferStage::Reconstructing(Some(k)) = card.offer.stage {
            let track = Rect::from_min_max(u(PAD + 22.0, 34.0), u(CARD.x - CLOSE_W - 4.0, 37.0));
            p.rect_filled(track, 1.5 * s, theme::white(0.12));
            p.rect_filled(Rect::from_min_size(track.min, vec2(track.width() * k.clamp(0.0, 1.0), track.height())), 1.5 * s, theme::INDIGO);
        }
    }
    if let Some(close) = rect_of(Part::Close) {
        let on = hover == Some(Part::Close);
        if on {
            p.circle_filled(close.center(), 15.0 * s, theme::white(0.16));
        }
        widgets::icon(p, close.center(), icons::X, 15.0 * s, if on { theme::fg() } else { theme::fg_2() });
    }
    let half = (CARD.x - PAD * 2.0 - GAP) / 2.0;
    let slot_rect = |public: bool| ur(Rect::from_min_size(pos2(PAD + if public { half + GAP } else { 0.0 }, ROW_TOP), vec2(half, ROW_H)));
    // Both buttons' words at one size: the largest at which each fits its own button.
    let shown = if card.confirming { [(CANCEL, rect_of(Part::No)), (YES_PUBLIC, rect_of(Part::Yes))] } else { [(SHARE_WITH_FRIENDS, Some(slot_rect(false))), (SHARE_PUBLICLY, Some(slot_rect(true)))] };
    let words_size = shown
        .iter()
        .filter_map(|(words, rect)| rect.map(|r| sized(p, short(words), &[14.0 * s, 13.0 * s, 12.0 * s, 11.0 * s], r.width() - 46.0 * s)))
        .fold(14.0 * s, f32::min);
    let button = |rect: Rect, glyph: &str, words: &str, under: Option<&str>, primary: bool, lit: bool| {
        let fill = match (primary, lit) {
            (true, true) => theme::mix(theme::accent(), theme::fg(), 0.25),
            (true, false) => theme::accent(),
            (false, true) => theme::white(0.22),
            (false, false) => theme::white(0.10),
        };
        p.rect_filled(rect, rect.height() / 2.0, fill);
        if !primary {
            p.rect_stroke(rect, rect.height() / 2.0, egui::Stroke::new(1.0 * s, theme::white(if lit { 0.4 } else { 0.18 })), egui::StrokeKind::Inside);
        }
        let ink = if primary { theme::ink_950() } else { theme::fg() };
        let room = rect.width() - 46.0 * s;
        let size = words_size;
        let wide = p.layout_no_wrap(words.to_string(), egui::FontId::proportional(size), ink).size().x.min(room);
        let left = rect.center().x - (wide + 22.0 * s) / 2.0;
        let y = if under.is_some() { rect.center().y - 7.0 * s } else { rect.center().y };
        widgets::icon(p, pos2(left + 8.0 * s, y), glyph, 15.0 * s, ink);
        widgets::text_truncated(p, pos2(left + 22.0 * s, y), Align2::LEFT_CENTER, &Txt::new(words, size).weight(weight::SEMIBOLD).color(ink), room + 2.0 * s);
        // What it would earn, under its words.
        if let Some(under) = under {
            let room = rect.width() - 10.0 * s;
            let small = sized(p, under, &[11.0 * s, 10.0 * s, 9.5 * s], room);
            widgets::text_truncated(p, pos2(rect.center().x, rect.center().y + 10.0 * s), Align2::CENTER_CENTER, &Txt::new(under, small).weight(weight::SEMIBOLD).color(theme::alpha(ink, 0.8)), room);
        }
    };
    let state = |rect: Rect, glyph: &str, words: &str, tint: Color32, cancel: bool, lit: bool| {
        p.rect_filled(rect, rect.height() / 2.0, theme::white(if lit { 0.16 } else { 0.06 }));
        let room = rect.width() - 34.0 * s;
        // Nothing under them: the words take a second line, a third in the smallest, before any is cut.
        if !cancel {
            let laid = |size: f32| {
                let mut job = Txt::new(words, size * s).weight(weight::SEMIBOLD).color(theme::fg()).line_height(size * 1.2 * s).job(room);
                job.wrap.max_rows = if size < 10.0 { 3 } else { 2 };
                job.wrap.break_anywhere = false;
                p.layout_job(job)
            };
            let galley = [12.5, 12.0, 11.0, 10.5, 9.5].into_iter().map(laid).find(|g| !g.elided && g.size().x <= room + 1.0).unwrap_or_else(|| laid(9.5));
            widgets::icon(p, pos2(rect.left() + 16.0 * s, rect.center().y), glyph, 14.0 * s, tint);
            p.galley(pos2(rect.left() + 28.0 * s, rect.center().y - galley.size().y / 2.0), galley, theme::fg());
            return;
        }
        let size = sized(p, words, &[12.5 * s, 12.0 * s, 11.0 * s, 10.5 * s], room);
        let y = rect.center().y - 7.0 * s;
        widgets::icon(p, pos2(rect.left() + 16.0 * s, y), glyph, 14.0 * s, tint);
        widgets::text_truncated(p, pos2(rect.left() + 28.0 * s, y), Align2::LEFT_CENTER, &Txt::new(words, size).weight(weight::SEMIBOLD).color(theme::fg()), room);
        let ink = if lit { theme::fg() } else { theme::fg_2() };
        widgets::text_truncated(p, pos2(rect.left() + 28.0 * s, rect.center().y + 9.0 * s), Align2::LEFT_CENTER, &Txt::new(tr(CANCEL), 11.0 * s).weight(weight::SEMIBOLD).color(ink), room);
    };
    // A button's words on two lines at most, as large as they go.
    let two_lines = |rect: Rect, words: &str, primary: bool, lit: bool| {
        let fill = match (primary, lit) {
            (true, true) => theme::mix(theme::accent(), theme::fg(), 0.25),
            (true, false) => theme::accent(),
            (false, lit) => theme::white(if lit { 0.22 } else { 0.10 }),
        };
        let round = 18.0 * s;
        p.rect_filled(rect, round, fill);
        if !primary {
            p.rect_stroke(rect, round, egui::Stroke::new(1.0 * s, theme::white(if lit { 0.4 } else { 0.18 })), egui::StrokeKind::Inside);
        }
        let ink = if primary { theme::ink_950() } else { theme::fg() };
        let room = rect.width() - 14.0 * s;
        let laid = |size: f32| {
            let mut job = Txt::new(words, size * s).weight(weight::SEMIBOLD).color(ink).line_height(size * 1.25 * s).job(room);
            job.wrap.max_rows = 2;
            job.wrap.break_anywhere = false;
            job.halign = egui::Align::Center;
            p.layout_job(job)
        };
        let galley = [13.0, 12.0, 11.0, 10.0, 9.5].into_iter().map(laid).find(|g| !g.elided && g.size().x <= room + 1.0).unwrap_or_else(|| laid(9.5));
        p.galley(pos2(rect.center().x, rect.center().y - galley.size().y / 2.0), galley, ink);
    };
    if let (Some(make), false) = (&card.make, card.confirming) {
        for (part, rect) in ways(make.vr) {
            let (rect, lit) = (ur(rect), hover == Some(part));
            match part {
                Part::There => two_lines(rect, &format!("{} {}", tr(ON_ANOTHER), make.computer), true, lit),
                Part::Here => two_lines(rect, tr(HERE_NOW), false, lit),
                _ => two_lines(rect, tr(AFTER_VR), false, lit),
            }
        }
    } else if card.confirming {
        if let Some(no) = rect_of(Part::No) {
            button(no, icons::X, tr(CANCEL), None, false, hover == Some(Part::No));
        }
        if let Some(yes) = rect_of(Part::Yes) {
            button(yes, icons::GLOBE, short(YES_PUBLIC), None, true, hover == Some(Part::Yes));
        }
    } else {
        for public in [false, true] {
            let step = if public { &card.offer.public } else { &card.offer.people };
            let rect = slot_rect(public);
            let lit = hover == Some(if public { Part::Public } else { Part::Friends });
            match step_words(step, public) {
                None if public => button(rect, icons::GLOBE, short(SHARE_PUBLICLY), earns(&card.offer).as_deref(), true, lit),
                None => button(rect, icons::USERS, short(SHARE_WITH_FRIENDS), None, false, lit),
                Some((glyph, words, tint)) => state(rect, glyph, &words, tint, matches!(step, Step::Busy { making: true, .. }), lit),
            }
        }
    }
    // Under the buttons, what sharing publicly means, in one line (and what it would earn, when the world's lookup said).
    if !card.confirming {
        let words = tr(under(card)).to_string();
        let room = (CARD.x - PAD * 2.0) * s;
        let size = sized(p, &words, &[11.5 * s, 11.0 * s, 10.5 * s, 10.0 * s], room);
        widgets::text_truncated(p, u(PAD, ROW_TOP + ROW_H + 15.0), Align2::LEFT_CENTER, &Txt::new(words, size).color(theme::fg_2()), room);
    }
    // At its foot, quiet: no more of these cards.
    if card.confirming {
        return;
    }
    if card.make.is_some() {
        let lit = hover == Some(Part::Shares);
        let ink = if lit { theme::fg() } else { theme::fg_2() };
        let words = short(SHARE);
        let room = (CARD.x - OFF_W - PAD - 40.0) * s;
        let size = sized(p, words, &[12.0 * s, 11.0 * s, 10.0 * s, 9.5 * s], room);
        let wide = p.layout_no_wrap(words.to_string(), egui::FontId::proportional(size), ink).size().x.min(room);
        let pill = Rect::from_min_size(u(CARD.x - PAD + 3.0, OFF_TOP + 8.0) - vec2(wide + 40.0 * s, 0.0), vec2(wide + 40.0 * s, 26.0 * s));
        p.rect_filled(pill, pill.height() / 2.0, theme::white(if lit { 0.16 } else { 0.07 }));
        widgets::icon(p, pos2(pill.left() + 17.0 * s, pill.center().y), icons::USERS, 13.0 * s, ink);
        widgets::text_truncated(p, pos2(pill.left() + 29.0 * s, pill.center().y), Align2::LEFT_CENTER, &Txt::new(words, size).weight(weight::MEDIUM).color(ink), room + 2.0 * s);
    }
    let lit = hover == Some(Part::Off);
    let words = tr(ex::DONT_ASK);
    let room = (OFF_W - PAD - 34.0) * s;
    let size = sized(p, words, &[12.0 * s, 11.5 * s, 11.0 * s, 10.5 * s], room);
    let ink = if lit { theme::fg() } else { theme::fg_2() };
    let wide = p.layout_no_wrap(words.to_string(), egui::FontId::proportional(size), ink).size().x.min(room);
    let pill = Rect::from_min_size(u(PAD - 3.0, OFF_TOP + 8.0), vec2(wide + 40.0 * s, 26.0 * s));
    p.rect_filled(pill, pill.height() / 2.0, theme::white(if lit { 0.16 } else { 0.07 }));
    widgets::icon(p, pos2(pill.left() + 17.0 * s, pill.center().y), icons::EYE_SLASH, 13.0 * s, ink);
    widgets::text_truncated(p, pos2(pill.left() + 29.0 * s, pill.center().y), Align2::LEFT_CENTER, &Txt::new(words, size).weight(weight::MEDIUM).color(ink), room + 2.0 * s);
}

/// The card once "Don't ask again" was pressed: that it is off, and where to turn it back on. A press anywhere on it closes it.
fn paint_said(p: &Painter, at: Pos2, s: f32, hover: Option<Part>) {
    let u = |x: f32, y: f32| at + vec2(x, y) * s;
    widgets::icon(p, u(PAD + 8.0, 24.0), icons::EYE_SLASH, 16.0 * s, theme::accent());
    let room = (CARD.x - CLOSE_W - PAD - 24.0) * s;
    let title = tr(ex::OFFER_OFF_DONE);
    let size = sized(p, title, &[15.0 * s, 14.0 * s, 13.0 * s, 12.0 * s], room);
    widgets::text_truncated(p, u(PAD + 22.0, 24.0), Align2::LEFT_CENTER, &Txt::new(title, size).weight(weight::SEMIBOLD).color(theme::fg()), room);
    let mut job = Txt::new(tr(ex::OFFER_OFF_WHERE), 13.0 * s).color(theme::fg_2()).line_height(18.0 * s).job((CARD.x - PAD * 2.0) * s);
    job.wrap.max_rows = 6;
    p.galley(u(PAD, 48.0), p.layout_job(job), theme::fg_2());
    widgets::icon(p, u(CARD.x - CLOSE_W / 2.0, 22.0), icons::X, 15.0 * s, if hover.is_some() { theme::fg() } else { theme::fg_2() });
}

/// A digest of what its picture shows besides the part under the pointer and the language.
pub fn look(card: &OfferCard) -> u64 {
    crate::overlay::floating::prompt::look_of((card.offer.id, format!("{:?}{:?}{:?}{:?}", card.offer.public, card.offer.people, card.offer.stage, card.offer.would_earn), card.confirming, card.asks_first, card.offer.off_until_ms > 0, format!("{:?}{:?}{}", card.make, card.away, card.costs)))
}

/// In a headset: pixels a unit, its picture, its width in the play space (a button 4 cm high there), where it goes: the world
/// notice's place, under where the eyes rest and to the right ([`crate::world_notice::VR_ARRIVAL_SPOT`]).
pub const VR_S: f32 = 2.2;
pub const VR_PX: [u32; 2] = [748, 365];
pub const VR_WIDTH_M: f32 = 0.27;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controller::explorer::OfferStage;

    fn card(public: Step, people: Step, asks_first: bool, confirming: bool) -> OfferCard {
        OfferCard {
            offer: Offer { id: 7, key: "C:/Sessions/2026-12-02_10-00-00".into(), world_id: "wrld_x".into(), would_earn: Some(1.0), until_ms: u64::MAX, public, people, stage: OfferStage::Saved, fresh: true, off_until_ms: 0 },
            asks_first,
            confirming,
            costs: false,
            make: None,
            away: None,
        }
    }

    /// The card right after a capture in a headset, with another computer able to make its 3D view.
    fn asking_where() -> (crate::state::Snapshot, OfferCard) {
        let mut snap = crate::state::Snapshot::new(Default::default());
        crate::made_on::made_up::with_helpers(&mut snap);
        snap.steamvr.running = true;
        snap.explorer.offer = Some(card(Step::Idle, Step::Idle, true, false).offer);
        let shown = wanted(&snap, None, None, None).unwrap();
        (snap, shown)
    }

    /// Batch 1236: another computer can make it, so the same card asks that first, that computer before here and after VR; a press goes there
    /// and brings the shares, which are one press away at any time. "Don't ask again" stays, and does what it did.
    #[test]
    fn it_first_asks_where_when_another_computer_can_make_it() {
        let (mut snap, shown) = asking_where();
        let found = |c: &OfferCard| parts(c).into_iter().map(|(p, _)| p).collect::<Vec<_>>();
        assert_eq!(found(&shown), [Part::Off, Part::Shares, Part::There, Part::Here, Part::Later, Part::Close]);
        let key = shown.offer.key.clone();
        assert_eq!(press(&shown, Part::There), Some(Press::Make(key.clone(), To::On("studio".into()))), "the fastest one");
        assert_eq!(press(&shown, Part::Here), Some(Press::Make(key.clone(), To::Here)));
        assert_eq!(press(&shown, Part::Later), Some(Press::Make(key, To::AfterVr)));
        assert_eq!(press(&shown, Part::Shares), Some(Press::Shares));
        assert_eq!(press(&shown, Part::Off), Some(Press::Explorer(Command::OfferOff { offer: 7 })));
        // Chosen, or its shares asked for: the card there was before.
        let shares = wanted(&snap, None, Some(7), Some(7)).unwrap();
        assert_eq!(found(&shares), [Part::Off, Part::Friends, Part::Public, Part::Close]);
        // On a screen there is no VR to leave.
        snap.n4n0.desktop_mode = true;
        assert!(!found(&wanted(&snap, None, None, None).unwrap()).contains(&Part::Later));
        snap.n4n0.desktop_mode = false;
        // On its way there: how far, on its first line.
        crate::made_on::made_up::job(&mut snap, std::path::Path::new(&shown.offer.key), false, orbiters_device_reconstruct::State::Running, 400);
        let away = wanted(&snap, None, Some(7), None).unwrap();
        assert_eq!((away.make.is_none(), away.away.as_deref()), (true, Some("On Studio PC · 47.0%")));
        // Nothing of it once made, half made here, or without another computer.
        for stage in [OfferStage::Ready, OfferStage::Reconstructing(Some(0.6))] {
            let (mut snap, _) = asking_where();
            snap.explorer.offer.as_mut().unwrap().stage = stage;
            assert_eq!(wanted(&snap, None, None, None).unwrap().make, None, "{stage:?}");
        }
        let (mut snap, _) = asking_where();
        snap.devices.reconstruction = None;
        assert_eq!(wanted(&snap, None, None, None).unwrap().make, None);
        // Turned off: no card at all.
        let (mut snap, _) = asking_where();
        let mut settings = (*snap.settings).clone();
        settings.explorer.capture_offers = false;
        snap.settings.set(settings);
        assert_eq!(wanted(&snap, None, None, None), None);
    }

    /// Enzo, batch 1205: a 3D picture shared from VRChat's camera (publicly, waiting for its 3D view), then the camera closed: "Its 3D view is
    /// next in line … Shares when ready" popped up in the world, "useless and annoying". A picture whose sharing is decided brings no card
    /// up, in a headset or on the desktop; one with nothing decided still gets its first offer; a card already up stays while the share
    /// pressed on it goes (its own answer).
    #[test]
    fn no_card_comes_up_for_a_picture_whose_sharing_was_decided() {
        let mut snap = crate::state::Snapshot::new(Default::default());
        snap.settings.orbit.camera_tiles = true;
        let offer = |public: Step, people: Step| Some(card(public, people, false, false).offer);
        let done = |people: u32| crate::controller::explorer::Done { people, earned: None, nothing: None, after: None, reached: None };
        // The camera open: its own row says it all, no card.
        snap.camera_open_said = Some(true);
        snap.explorer.offer = offer(Step::Idle, Step::Idle);
        assert_eq!(wanted(&snap, None, None, None), None);
        // The camera closed with nothing decided: the first offer comes up.
        snap.camera_open_said = Some(false);
        assert_eq!(wanted(&snap, None, None, None).map(|c| c.offer.id), Some(7), "the first offer for a picture with no decision");
        // Decided beside the camera (each way a share can stand), then the camera closed: nothing pops up.
        let waiting = Step::Busy { making: true, sent: None };
        for (public, people) in [
            (waiting.clone(), Step::Idle),
            (Step::Idle, waiting.clone()),
            (Step::Busy { making: false, sent: Some(0.4) }, Step::Idle),
            (Step::Done(done(0)), Step::Idle),
            (Step::Idle, Step::Done(done(2))),
            (Step::Failed("offline".into()), Step::Idle),
        ] {
            snap.explorer.offer = offer(public.clone(), people.clone());
            assert!(decided(snap.explorer.offer.as_ref().unwrap()));
            assert_eq!(wanted(&snap, None, None, None), None, "{public:?} {people:?}: decided, no card after the camera");
            // Pressed on the card itself, while it was up: it stays, saying how the share goes.
            assert_eq!(wanted(&snap, None, Some(7), None).map(|c| c.offer.public), Some(public), "the card that was up stays");
        }
        // A card up for another picture does not bring this one's.
        snap.explorer.offer = offer(waiting, Step::Idle);
        assert_eq!(wanted(&snap, None, Some(8), None), None);
    }

    /// Batch 1201 B round 2: its two shares and its cross; Share publicly asks first the first time, its Yes shares; nothing shares
    /// without one of those presses; with friends opens their list for that picture.
    #[test]
    fn its_presses_share_only_when_asked_and_ask_first_the_first_time() {
        let fresh = card(Step::Idle, Step::Idle, true, false);
        let found: Vec<Part> = parts(&fresh).into_iter().map(|(p, _)| p).collect();
        assert_eq!(found, [Part::Off, Part::Friends, Part::Public, Part::Close]);
        assert_eq!(press(&fresh, Part::Public), Some(Press::Ask(true)), "the first time: the question, nothing shared");
        assert_eq!(press(&fresh, Part::Friends), Some(Press::Friends(fresh.offer.key.clone())));
        assert_eq!(press(&fresh, Part::Close), Some(Press::Explorer(Command::OfferDismiss { offer: 7 })));
        let asking = card(Step::Idle, Step::Idle, true, true);
        assert_eq!(parts(&asking).into_iter().map(|(p, _)| p).collect::<Vec<_>>(), [Part::No, Part::Yes, Part::Close], "no \"Don't ask again\" beside the question");
        assert_eq!(press(&asking, Part::Yes), Some(Press::Explorer(Command::SharePublic { offer: 7, confirmed: true })));
        assert_eq!(press(&asking, Part::No), Some(Press::Ask(false)));
        let confirmed = card(Step::Idle, Step::Idle, false, false);
        assert_eq!(press(&confirmed, Part::Public), Some(Press::Explorer(Command::SharePublic { offer: 7, confirmed: false })));
    }

    /// Batch 1235 (Enzo: 'add a "don't ask again" button'): its press turns the cards off, the card says where they come back and then
    /// goes, no later picture brings one up, and the settings' switch does again.
    #[test]
    fn dont_ask_again_ends_the_cards_and_says_where_they_come_back() {
        let shown = card(Step::Idle, Step::Idle, true, false);
        assert_eq!(press(&shown, Part::Off), Some(Press::Explorer(Command::OfferOff { offer: 7 })));
        let mut snap = crate::state::Snapshot::new(Default::default());
        assert!(snap.settings.explorer.capture_offers, "on by default");
        snap.explorer.offer = Some(shown.offer.clone());
        assert!(wanted(&snap, None, None, None).is_some());
        // Pressed: off, and said for a moment; a press anywhere closes it, nothing on it shares.
        let mut settings = (*snap.settings).clone();
        settings.explorer.capture_offers = false;
        snap.settings.set(settings.clone());
        snap.explorer.offer.as_mut().unwrap().off_until_ms = ex::now_ms() + 60_000;
        let said = wanted(&snap, None, Some(7), None).expect("it says where they come back");
        assert_eq!(parts(&said), [(Part::Close, Rect::from_min_size(Pos2::ZERO, CARD))]);
        snap.explorer.offer.as_mut().unwrap().off_until_ms = 1;
        assert_eq!(wanted(&snap, None, Some(7), None), None, "then it goes");
        // The next picture: nothing. Turned on again in the settings: its card.
        snap.explorer.offer = Some(shown.offer.clone());
        assert_eq!(wanted(&snap, None, None, None), None);
        settings.explorer.capture_offers = true;
        snap.settings.set(settings);
        assert!(wanted(&snap, None, None, None).is_some());
    }

    /// A share waiting for the 3D view says so on its own button, which calls it off; one on its way takes no press and keeps the card
    /// (no cross until it ends); one that failed tries again.
    #[test]
    fn a_waiting_share_is_said_and_can_be_called_off() {
        let waiting = card(Step::Busy { making: true, sent: None }, Step::Idle, false, false);
        assert!(parts(&waiting).iter().any(|(p, _)| *p == Part::Public));
        assert_eq!(press(&waiting, Part::Public), Some(Press::Explorer(Command::ShareCancel { offer: 7, public: true })));
        assert!(parts(&waiting).iter().any(|(p, _)| *p == Part::Close), "waiting is no upload: it may be put away");
        let sending = card(Step::Busy { making: false, sent: Some(0.3) }, Step::Idle, false, false);
        let found: Vec<Part> = parts(&sending).into_iter().map(|(p, _)| p).collect();
        assert_eq!(found, [Part::Off, Part::Friends], "nothing to press on the share on its way, and no cross");
        let failed = card(Step::Failed("No network".into()), Step::Idle, false, false);
        assert_eq!(press(&failed, Part::Public), Some(Press::Explorer(Command::SharePublic { offer: 7, confirmed: false })));
    }

    /// Its parts are a laser's size in a headset and lie whole on the card; the hit order finds the cross over nothing else.
    #[test]
    fn its_parts_fit_and_are_a_laser_s_size() {
        assert!((VR_PX[0] as f32 - CARD.x * VR_S).abs() < 1.0 && (VR_PX[1] as f32 - CARD.y * VR_S).abs() < 1.0);
        let metres = VR_WIDTH_M / CARD.x;
        for c in [card(Step::Idle, Step::Idle, true, false), card(Step::Idle, Step::Idle, true, true), asking_where().1] {
            for (part, rect) in parts(&c) {
                assert!(Rect::from_min_size(Pos2::ZERO, CARD).contains_rect(rect), "{part:?}");
                assert!(rect.height() * metres >= 0.033, "{part:?}: {} m", rect.height() * metres);
                assert_eq!(part_at(&c, rect.center()), Some(part));
            }
        }
        assert_eq!(part_at_uv(&card(Step::Idle, Step::Idle, false, false), [0.99, 0.05]), Some(Part::Close));
    }

    #[test]
    fn it_paints_in_every_language() {
        for language in orbiters_i18n::Language::TRANSLATED {
            orbiters_i18n::in_language(language, || {
                for c in [asking_where().1, card(Step::Idle, Step::Idle, true, false), card(Step::Idle, Step::Idle, true, true), card(Step::Busy { making: true, sent: None }, Step::Done(ex::Done { people: 2, earned: None, nothing: None, after: None, reached: None }), false, false)] {
                    for word in [SHARE_WITH_FRIENDS, WHEN_READY, NOT_SHARED, SHARED_PUBLICLY, ON_ANOTHER, HERE_NOW, AFTER_VR, KEEPS_FPS, SHARE, ex::DONT_ASK, ex::OFFER_OFF_DONE, ex::OFFER_OFF_WHERE, ex::OFFERS_SWITCH, ex::OFFERS_SWITCH_WHY] {
                        assert_ne!(tr(word), word, "{language:?}");
                    }
                    let mut canvas = crate::overlay::Canvas::new(VR_PX[0], VR_PX[1]);
                    for _ in 0..2 {
                        canvas.paint(0.0, |p| paint(p, Pos2::ZERO, VR_S, 0.66, &c, Some(Part::Public)));
                    }
                    assert!(canvas.pixels().iter().any(|&b| b != 0));
                }
            });
        }
    }

    /// The words drawn cut with an ellipsis (or past their lines), as the card paints them in the language of this thread.
    fn cut(canvas: &mut crate::overlay::Canvas, c: &OfferCard) -> Vec<String> {
        fn read(shape: &egui::Shape, out: &mut Vec<String>) {
            match shape {
                egui::Shape::Vec(list) => list.iter().for_each(|s| read(s, out)),
                egui::Shape::Text(t) if t.galley.elided => out.push(t.galley.job.text.clone()),
                _ => {}
            }
        }
        // Twice: a language's letters are there from the second time on.
        for _ in 0..2 {
            canvas.paint(0.0, |p| paint(p, Pos2::ZERO, VR_S, 0.66, c, None));
        }
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, CARD * VR_S)), ..Default::default() };
        let mut full = canvas.ctx.run_ui(raw, |ui| paint(ui.painter(), Pos2::ZERO, VR_S, 0.66, c, None));
        full.textures_delta.clear();
        let mut out = Vec::new();
        full.shapes.iter().for_each(|s| read(&s.shape, &mut out));
        out
    }

    /// Every word of the card is whole in every language: its buttons, the question's, and what each slot says once it was pressed.
    #[test]
    fn nothing_on_it_is_cut_in_any_language() {
        let done = |people| Step::Done(ex::Done { people, earned: None, nothing: None, after: None, reached: None });
        let slots = || {
            vec![
                Step::Idle,
                Step::Busy { making: true, sent: None },
                Step::Busy { making: false, sent: Some(0.45) },
                Step::Busy { making: false, sent: None },
                done(12),
                Step::Failed(String::new()),
                Step::Limited,
                Step::Explicit,
            ]
        };
        let mut cards = vec![asking_where().1, card(Step::Idle, Step::Idle, true, true)];
        cards.extend(slots().into_iter().zip(slots()).map(|(public, people)| card(public, people, false, false)));
        for earns in [0.0, 0.25] {
            let mut c = card(Step::Idle, Step::Idle, true, false);
            c.offer.would_earn = Some(earns);
            cards.push(c);
        }
        cards.push(OfferCard { costs: true, ..card(Step::Idle, Step::Idle, true, false) });
        for stage in [OfferStage::Reconstructing(None), OfferStage::Reconstructing(Some(0.45)), OfferStage::Ready] {
            let mut c = card(Step::Idle, Step::Idle, true, false);
            c.offer.stage = stage;
            cards.push(c);
        }
        let mut off = card(Step::Idle, Step::Idle, true, false);
        off.offer.off_until_ms = u64::MAX;
        cards.push(off);
        let mut wrong = Vec::new();
        for language in orbiters_i18n::Language::ALL {
            orbiters_i18n::in_language(language, || {
                let mut canvas = crate::overlay::Canvas::new(VR_PX[0], VR_PX[1]);
                for c in &cards {
                    wrong.extend(cut(&mut canvas, c).into_iter().map(|t| format!("{language:?}: {t}")));
                }
            });
        }
        assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
    }

    /// A share makes its files on this computer first: beside a game the card says what that may cost, while a share can still be pressed.
    #[test]
    fn a_share_beside_a_game_says_what_it_costs() {
        let mut c = card(Step::Idle, Step::Idle, false, false);
        assert_eq!(under(&c), SHARE_PUBLICLY_WHY);
        c.costs = true;
        assert_eq!(under(&c), NOW_COST);
        let gone = || Step::Done(ex::Done { people: 2, earned: None, nothing: None, after: None, reached: None });
        assert_eq!(under(&OfferCard { costs: true, ..card(gone(), gone(), false, false) }), SHARE_PUBLICLY_WHY);
        let (_, asking) = asking_where();
        assert_eq!(under(&OfferCard { costs: true, ..asking }), KEEPS_FPS, "the question of where comes first");
        let mut s = crate::state::Snapshot::new(Default::default());
        s.vrchat.running = true;
        assert!(s.game_here());
        s.vrchat.remote = true;
        assert!(!s.game_here(), "on another computer");
    }

    /// Without another computer the card is the one there always was, in a game and out of it: no question of where, no word of a cost.
    #[test]
    fn without_another_computer_the_card_is_as_it_was() {
        for vr in [false, true] {
            for playing in [false, true] {
                let mut s = crate::state::Snapshot::new(Default::default());
                (s.vrchat.running, s.steamvr.running) = (playing, vr);
                s.explorer.offer = Some(card(Step::Idle, Step::Idle, true, false).offer);
                let shown = wanted(&s, None, None, None).unwrap();
                assert!(shown.make.is_none() && shown.away.is_none() && !shown.costs, "VR {vr}, playing {playing}");
                assert_eq!(under(&shown), SHARE_PUBLICLY_WHY);
                assert!(!parts(&shown).iter().any(|(p, _)| matches!(p, Part::There | Part::Here | Part::Later | Part::Shares)));
                crate::made_on::made_up::with_helpers(&mut s);
                assert_eq!(wanted(&s, None, None, None).unwrap().costs, playing, "with one, it says so in a game");
                s.devices.reconstruction.as_mut().unwrap().computers.clear();
                assert!(!wanted(&s, None, None, None).unwrap().costs);
            }
        }
    }
}
