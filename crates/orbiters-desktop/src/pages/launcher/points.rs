//! The member's Explorer points (REQUEST19 1: "I would like the explorer points to be on the home page tab as well"): since
//! b1216/shell [4] a small element in the window's top bar, on every page ([`top_bar`]), no longer on Home's banner. It reads the same standing as
//! Settings' account card ([`crate::controller::explorer::Status::points`], read from Orbiters by the tray service) and says
//! it the same way: the title in the accent, the points, what the next title takes, and the thin line of the way to it.
//! Pressed, it grows into a small window with the way through every title and the latest captures ([`super::explorer_window`]), whose
//! button goes to Settings, where the points live with the switch for the notice in worlds without a 3D picture.
//!
//! Signed out of Orbiters there are no points to show (as in Settings): no chip. What Orbiters said last is kept on this computer
//! ([`crate::controller::explorer_points`]) and shows from the first frame; only before its very first answer the chip is the
//! compass alone, without a number.

use crate::controller::explorer as ex;
use crate::state::Snapshot;
use egui::{pos2, vec2, Align2, CursorIcon, Id, Rect, Sense, Ui};
use orbiters_core::explorer::Explorer;
use orbiters_i18n::{mark, tr};
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::icons;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets;

/// How points are earned: under where the member stands in the hover, and at the foot of the window the chip grows into.
pub const HOW_EARNED: &str = mark("Earned by sharing the first public 3D pictures of a world.");

/// What the chip shows.
#[derive(Clone, Debug, PartialEq)]
pub enum Chip {
    /// Signed in, Orbiters never said them on this computer.
    Waiting,
    /// Where the member stands: the title (in the language now), the points in words, what the next title takes, and how
    /// far along the way to it (0 to 1).
    Standing { title: Option<String>, points: String, next: Option<String>, progress: f32, count: String },
}

/// The chip for this snapshot: none while signed out of Orbiters (Settings shows the points only signed in, too).
pub fn chip(snap: &Snapshot) -> Option<Chip> {
    if !crate::controller::explorer_points::member_shown(&snap.account.state) {
        return None;
    }
    Some(match snap.explorer.points.as_ref() {
        None => Chip::Waiting,
        Some(e) => standing(e),
    })
}

/// Where `e` stands, in the words Settings uses ([`ex::standing_words`]'s parts).
fn standing(e: &Explorer) -> Chip {
    let next = e.next_title().map(|next| {
        let title = orbiters_core::explorer::Title { key: next.key.clone(), points: next.points, name: next.name.clone() };
        orbiters_i18n::tr!("{remaining} to {title}", remaining = orbiters_ui::format::points(next.remaining), title = ex::title_name(&title))
    });
    // Towards the next title as the list names it when the answer left `next` out (an older answer), as the words do.
    let progress = Explorer { next: e.next_title(), ..e.clone() }.progress();
    Chip::Standing { title: e.title.as_ref().map(ex::title_name), points: ex::points_words(e.points), next, progress, count: orbiters_ui::format::points(e.points) }
}

impl Chip {
    /// What it says in one line: "Explorer · 12.5 points · 37.5 to Navigator".
    pub fn line(&self) -> String {
        match self {
            Chip::Waiting => tr(ex::EXPLORER_POINTS).to_string(),
            Chip::Standing { title, points, next, .. } => [title.as_deref(), Some(points.as_str()), next.as_deref()].into_iter().flatten().collect::<Vec<_>>().join(" · "),
        }
    }

    /// What its hover says.
    pub(crate) fn hint(&self) -> String {
        match self {
            Chip::Waiting => format!("{}\n{}", tr(ex::EXPLORER_POINTS), tr(HOW_EARNED)),
            Chip::Standing { .. } => format!("{}: {}\n{}", tr(ex::EXPLORER_POINTS), self.line(), tr(HOW_EARNED)),
        }
    }
}

/// The rank in the window's top bar (b1216/shell [4], owner: "put the explorer points and progress bar on the top bar in
/// a much smaller compressed element so we still have room to grab the top bar and move the app around"): the title and
/// the points ("Explorer · 36 points"), a thin line of the way to the next title under them, the rest in its hover. In a
/// narrower bar it drops the word, then keeps the points alone, then goes: it gives way before N4N0's bar or the room
/// that drags the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TopForm {
    /// "Explorer · 36 points".
    Full,
    /// "Explorer · 36".
    Short,
    /// "36" (or, before Orbiters said them, the mark alone).
    Points,
}

/// The forms from the widest to the narrowest.
const TOP_FORMS: [TopForm; 3] = [TopForm::Full, TopForm::Short, TopForm::Points];

/// The top bar element's height (N4N0's bar's) and insets.
const TOP_H: f32 = 28.0;
const TOP_LEAD: f32 = 29.0;
const TOP_PAD: f32 = 11.0;

/// The words of a form: the title in the accent (when there is one), then the rest.
fn top_words(chip: &Chip, form: TopForm) -> (Option<String>, String) {
    match (chip, form) {
        (Chip::Waiting, _) => (None, String::new()),
        (Chip::Standing { title: Some(t), points, .. }, TopForm::Full) => (Some(t.clone()), format!(" · {points}")),
        (Chip::Standing { title: Some(t), count, .. }, TopForm::Short) => (Some(t.clone()), format!(" · {count}")),
        (Chip::Standing { title: None, points, .. }, TopForm::Full | TopForm::Short) => (None, points.clone()),
        (Chip::Standing { count, .. }, TopForm::Points) => (None, count.clone()),
    }
}

fn top_txt(text: &str, accent: bool) -> Txt {
    if accent {
        Txt::new(text, 11.5).weight(weight::SEMIBOLD).color(theme::accent())
    } else {
        Txt::new(text, 11.5).weight(weight::MEDIUM).color(theme::fg_2())
    }
}

/// The element's width in a form.
fn top_width(ui: &Ui, chip: &Chip, form: TopForm) -> f32 {
    let (title, rest) = top_words(chip, form);
    let words = title.map_or(0.0, |t| widgets::text_size(ui, &top_txt(&t, true)).x) + if rest.is_empty() { 0.0 } else { widgets::text_size(ui, &top_txt(&rest, false)).x };
    if words == 0.0 {
        TOP_H + 4.0
    } else {
        (TOP_LEAD + words + TOP_PAD).ceil()
    }
}

/// The widest form, down to `least`, that fits in `room` across: `widths` are [`TOP_FORMS`]' widths.
pub fn top_fit(widths: [f32; 3], room: f32, least: TopForm) -> Option<TopForm> {
    let last = TOP_FORMS.iter().position(|f| *f == least).unwrap_or(TOP_FORMS.len() - 1);
    TOP_FORMS.into_iter().zip(widths).take(last + 1).find(|(_, w)| *w <= room).map(|(form, _)| form)
}

/// Draws the element ending at `right` (its top at `top`), in what is left from `left_min`, in a form down to `least`;
/// where it went and whether it was pressed. Nothing when even that form does not fit.
pub fn top_bar(ui: &mut Ui, chip: &Chip, left_min: f32, right: f32, top: f32, least: TopForm) -> Option<(Rect, bool)> {
    let ctx = ui.ctx().clone();
    let form = top_fit(TOP_FORMS.map(|form| top_width(ui, chip, form)), right - left_min, least)?;
    let w = top_width(ui, chip, form);
    let rect = Rect::from_min_size(pos2(right - w, top), vec2(w, TOP_H));
    let id = Id::unique("top-bar-explorer-points");
    let resp = ui.interact(rect, id, Sense::click());
    let hover = anim::toggle(&ctx, id.with("hover"), resp.hovered(), Spring::SNAPPY);
    let press = anim::toggle(&ctx, id.with("press"), resp.is_pointer_button_down_on(), Spring::SNAPPY);
    let br = Rect::from_center_size(rect.center(), rect.size() * (1.0 - 0.05 * press));
    let p = ui.painter().clone();
    let radius = theme::radius(br.height() * 0.5);
    p.rect_filled(br, radius, theme::white(0.035 + 0.085 * hover));
    if hover > 0.01 {
        p.rect_stroke(br, radius, egui::Stroke::new(1.0, theme::white(0.16 * hover)), egui::StrokeKind::Inside);
    }
    let (title, rest) = top_words(chip, form);
    let text_y = br.center().y - 1.5;
    if title.is_none() && rest.is_empty() {
        widgets::icon(&p, pos2(br.center().x, text_y), icons::COMPASS, 14.0, theme::alpha(theme::accent(), 0.7));
    } else {
        widgets::icon(&p, pos2(br.left() + 17.0, text_y), icons::COMPASS, 13.5, theme::accent());
    }
    let mut x = br.left() + TOP_LEAD;
    if let Some(t) = &title {
        x = widgets::text(&p, pos2(x, text_y), Align2::LEFT_CENTER, &top_txt(t, true)).right();
    }
    if !rest.is_empty() {
        widgets::text(&p, pos2(x, text_y), Align2::LEFT_CENTER, &top_txt(&rest, false));
    }
    // The way to the next title: a thin line under the words (under the mark alone while waiting).
    let (from, to) = if title.is_none() && rest.is_empty() { (br.center().x - 7.0, br.center().x + 7.0) } else { (br.left() + TOP_LEAD, br.right() - TOP_PAD) };
    let track = Rect::from_min_max(pos2(from, br.bottom() - 6.5), pos2(to, br.bottom() - 4.5));
    p.rect_filled(track, theme::radius(1.0), theme::white(0.12));
    if let Chip::Standing { progress, .. } = chip {
        if *progress > 0.0 {
            p.rect_filled(Rect::from_min_size(track.min, vec2((track.width() * progress.clamp(0.0, 1.0)).max(2.0), track.height())), theme::radius(1.0), theme::accent());
        }
    }
    widgets::note_control(&ctx, &chip.line(), rect, true);
    let pressed = widgets::activated(&resp);
    resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(chip.hint());
    Some((rect, pressed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::AccountState;
    use orbiters_core::explorer::{Next, Title};

    fn snap(state: AccountState, points: Option<Explorer>) -> Snapshot {
        let mut s = Snapshot::new(orbiters_core::settings::Settings::default());
        s.account.state = state;
        s.explorer.points = points;
        s
    }

    fn title(key: &str, points: f64) -> Title {
        Title { key: key.into(), points, name: key.into() }
    }

    /// REQUEST19 1: the points on Home say what Settings says, in each state: signed out nothing, signed in and not said
    /// yet a waiting chip without a number, zero points the way to the first title, a title with the way to the next, and
    /// the top title alone; in the language chosen.
    #[test]
    fn home_points_follow_the_account_and_what_orbiters_said() {
        orbiters_i18n::in_language(orbiters_i18n::Language::En, || {
            let signed_in = || AccountState::SignedIn { username: "Sample".into() };
            assert_eq!(chip(&snap(AccountState::SignedOut, Some(Explorer::default()))), None, "signed out: no points shown");
            assert_eq!(chip(&snap(AccountState::Expired { username: Some("Sample".into()) }, None)), None);
            assert_eq!(chip(&snap(AccountState::Unknown, None)), None);
            assert_eq!(chip(&snap(signed_in(), None)), Some(Chip::Waiting), "signed in, not said yet");
            assert_eq!(chip(&snap(AccountState::Offline { username: Some("Sample".into()) }, None)), Some(Chip::Waiting), "offline keeps the account");
            assert_eq!(chip(&snap(signed_in(), None)).unwrap().line(), "Explorer points");
            let checking = || AccountState::Checking { username: Some("Sample".into()) };
            assert_eq!(chip(&snap(checking(), Some(Explorer { points: 3.0, ..Default::default() }))).unwrap().line(), "3 points", "the app just started: as kept, while the account is checked");
            assert_eq!(chip(&snap(AccountState::Checking { username: None }, None)), None);

            let titles = vec![title("explorer", 10.0), title("navigator", 50.0)];
            let zero = Explorer { points: 0.0, next: Some(Next { key: "explorer".into(), points: 10.0, name: "Explorer".into(), remaining: 10.0 }), titles: titles.clone(), ..Default::default() };
            let zero = chip(&snap(signed_in(), Some(zero))).unwrap();
            assert_eq!(zero.line(), "0 points · 10 to Explorer");
            assert!(matches!(zero, Chip::Standing { title: None, progress, .. } if progress == 0.0));

            let mid = Explorer { points: 12.5, title: Some(title("explorer", 10.0)), titles: titles.clone(), ..Default::default() };
            let mid = chip(&snap(signed_in(), Some(mid))).unwrap();
            assert_eq!(mid.line(), "Explorer · 12.5 points · 37.5 to Navigator");
            let Chip::Standing { progress, .. } = mid else { panic!() };
            assert!((progress - 2.5 / 40.0).abs() < 1e-4, "{progress}");

            let top = Explorer { points: 60.0, title: Some(title("navigator", 50.0)), titles, ..Default::default() };
            assert_eq!(chip(&snap(signed_in(), Some(top))).unwrap().line(), "Navigator · 60 points");
            let one = Explorer { points: 1.0, ..Default::default() };
            assert_eq!(chip(&snap(signed_in(), Some(one))).unwrap().line(), "1 point");
        });
        orbiters_i18n::in_language(orbiters_i18n::Language::Fr, || {
            let e = Explorer { points: 12.5, title: Some(title("explorer", 10.0)), titles: vec![title("explorer", 10.0), title("navigator", 50.0)], ..Default::default() };
            assert_eq!(chip(&snap(AccountState::SignedIn { username: "Sample".into() }, Some(e))).unwrap().line(), "Explorateur · 12,5 points · 37,5 avant Navigateur");
        });
    }

    /// b1216/shell [4]: in the top bar the element takes its full form where it fits, the points alone where only they
    /// fit, and nothing below that: N4N0's bar and the room that drags the window come first.
    #[test]
    fn the_top_bar_rank_gives_way_before_the_bar_and_the_drag_room() {
        let w = [150.0, 110.0, 52.0];
        assert_eq!(top_fit(w, 160.0, TopForm::Points), Some(TopForm::Full));
        assert_eq!(top_fit(w, 140.0, TopForm::Points), Some(TopForm::Short));
        assert_eq!(top_fit(w, 80.0, TopForm::Points), Some(TopForm::Points));
        assert_eq!(top_fit(w, 40.0, TopForm::Points), None);
        assert_eq!(top_fit(w, 80.0, TopForm::Short), None, "beside the whole world name only a form with the title");
        orbiters_i18n::in_language(orbiters_i18n::Language::En, || {
            let e = Explorer { points: 36.0, title: Some(title("explorer", 10.0)), titles: vec![title("explorer", 10.0), title("navigator", 50.0)], ..Default::default() };
            let c = chip(&snap(AccountState::SignedIn { username: "Sample".into() }, Some(e))).unwrap();
            assert_eq!(top_words(&c, TopForm::Full), (Some("Explorer".into()), " · 36 points".into()));
            assert_eq!(top_words(&c, TopForm::Short), (Some("Explorer".into()), " · 36".into()));
            assert_eq!(top_words(&c, TopForm::Points), (None, "36".into()));
            assert!(c.hint().contains("14 to Navigator"), "the detail is in the hover: {}", c.hint());
            let zero = Explorer { points: 0.0, titles: vec![title("explorer", 10.0)], ..Default::default() };
            let z = chip(&snap(AccountState::SignedIn { username: "Sample".into() }, Some(zero))).unwrap();
            assert_eq!(top_words(&z, TopForm::Full), (None, "0 points".into()), "no title yet: the points in words");
            assert_eq!(top_words(&z, TopForm::Short), (None, "0 points".into()));
            assert_eq!(top_words(&Chip::Waiting, TopForm::Full), (None, String::new()), "waiting: the mark alone");
        });
    }
}
