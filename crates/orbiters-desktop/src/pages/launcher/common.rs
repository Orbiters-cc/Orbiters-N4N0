//! The friends a person has in common with the account, in their profile's one scroll (batch 1329): each with their picture, pressed for
//! their own profile. What is known, and what is still asked of VRChat, is the service's (`controller/friends_graph.rs`), the same as the
//! friends' graph draws. Of hundreds only those in view are laid out, and only their pictures are asked for.

use super::modal::Entrance;
use super::person_card::Who;
use super::visit::{person_chip_at, CHIP_H};
use super::{Cx, State};
use crate::controller::groups::{Failure, Reply, Request};
use crate::pages::Job;
use egui::{pos2, vec2, Align2, Id, Rect, Ui};
use orbiters_core::friend_graph::{InCommon, Known};
use orbiters_core::launcher::{Friend, Presence, Source};
use orbiters_i18n::{tr, tr_n};
use orbiters_ui::feedback::shimmer;
use orbiters_ui::icons;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, Variant};
use std::collections::HashSet;

const HEAD_H: f32 = 24.0;
const GAP: f32 = 8.0;
const CELL_MIN_W: f32 = 168.0;
/// Rows on show before "Show all".
const FIRST: usize = 3;
const MORE_H: f32 = 38.0;
/// Asked again this often while some are still to come.
const AGAIN: f64 = 0.7;

/// The section, for one opening of the window.
#[derive(Default)]
pub(super) struct Section {
    asking: Job<Result<InCommon, Failure>>,
    /// When it was last asked, and whether the profile itself was there by then.
    asked: Option<(f64, bool)>,
    said: Option<InCommon>,
    /// What is on show was handed in (pictures of the page): nothing is asked.
    staged: bool,
    /// Those on the friends list, in the order they are shown in; of how long a list.
    shown: Option<(Vec<usize>, usize)>,
    all: bool,
}

impl Section {
    fn take(&mut self, said: InCommon) {
        if self.said.as_ref().is_none_or(|was| was.with != said.with) {
            self.shown = None;
        }
        self.said = Some(said);
    }

    fn known(&self) -> Known {
        self.said.as_ref().map_or(Known::Coming, |s| s.known)
    }

    /// Those in the game first, then by name. The order stays while somebody comes or goes.
    fn order(&mut self, friends: &[Friend]) -> &[usize] {
        if self.shown.as_ref().is_some_and(|(_, of)| *of != friends.len()) {
            self.shown = None;
        }
        let said = &self.said;
        &self.shown.get_or_insert_with(|| {
            let with: HashSet<&str> = said.iter().flat_map(|s| &s.with).map(String::as_str).collect();
            let mut order: Vec<usize> = (0..friends.len()).filter(|i| with.contains(friends[*i].id.as_str())).collect();
            order.sort_by_cached_key(|i| {
                let f = &friends[*i];
                let there = match f.presence { Presence::InGame => 0, Presence::Website => 1, Presence::Offline => 2 };
                (there, orbiters_i18n::sort_key(&f.name), f.id.clone())
            });
            (order, friends.len())
        }).0
    }
}

impl State {
    /// Pictures of the page: what is known of the profile on show.
    pub(crate) fn stand_in_common(&mut self, said: InCommon, all: bool) {
        if let Some(m) = self.modal.as_mut() {
            (m.common.staged, m.common.all) = (true, all);
            m.common.take(said);
        }
    }
}

/// Asks the service who it is, when the window opens, once their profile is read, and while some are still to come.
pub(super) fn ask(ctx: &egui::Context, cx: &Cx, state: &mut State, person: &str, clock: f64) {
    let signed_in = matches!(state.data.source, Source::SignedIn { .. }) && !state.stale() && !state.held();
    let own = state.data.me.as_ref().is_some_and(|m| m.id == person);
    let read = state.data.profile.as_ref().is_some_and(|p| p.friend.id == person && !p.loading);
    let scope = state.scope.clone().filter(|_| signed_in && !own);
    let Some(s) = state.modal.as_mut().map(|m| &mut m.common).filter(|s| !s.staged) else { return };
    let Some(scope) = scope else { return };
    if let Some(answer) = s.asking.take() {
        match answer {
            Ok(said) => s.take(said),
            Err(Failure::Busy) => {}
            Err(_) => {
                let with = s.said.as_ref().map(|s| s.with.clone()).unwrap_or_default();
                s.take(InCommon { with, known: Known::NotNow, unnamed: 0 });
            }
        }
    }
    let coming = s.known() == Known::Coming;
    let due = match s.asked {
        None => true,
        Some((at, was_read)) => (read && !was_read) || (coming && clock - at >= AGAIN),
    };
    if due && !s.asking.running() {
        s.asked = Some((clock, read));
        let (ctl, person) = (cx.ctl.clone(), person.to_owned());
        s.asking = Job::spawn(ctx, move || match ctl.groups(scope, Request::InCommon { person }) {
            Reply::InCommon(said) => Ok(said),
            Reply::Failed(f) => Err(f),
            _ => Err(Failure::Busy),
        });
    }
    if coming {
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(AGAIN));
    }
}

fn columns(width: f32) -> usize {
    (((width + GAP) / (CELL_MIN_W + GAP)).floor() as usize).clamp(1, 6)
}

/// What is said under the heading, where it is not simply who they are.
fn words(known: Known, any: bool) -> Option<&'static str> {
    Some(match known {
        Known::All if any => return None,
        Known::All => tr("No friends in common."),
        Known::Coming if any => return None,
        Known::Coming => tr("Reading your friends in common…"),
        Known::NotShared if any => tr("They do not share their friends. These are the ones who named them."),
        Known::NotShared => tr("They do not share their friends, so who you have in common cannot be known."),
        Known::OwnOff => tr("Your own VRChat account does not share its friends in common, so VRChat shows you nobody's. You can change that in VRChat's settings."),
        Known::OlderThere => tr("VRChat goes through another of your devices, whose N4N0 cannot ask for this yet. Update N4N0 there."),
        Known::NotNow | Known::Another => tr("VRChat cannot be asked now. Open this again in a while."),
    })
}

/// The section; whose picture was pressed, and where it is. `count`: how many VRChat counts. Nothing without a session to ask with.
pub(super) fn section(ui: &mut Ui, state: &mut State, person: &str, count: Option<u32>, who: Who, entrance: &mut Entrance) -> Option<(String, String, Rect)> {
    if matches!(who, Who::Own | Who::Met) || !matches!(state.data.source, Source::SignedIn { .. }) {
        return None;
    }
    let data = state.data.clone();
    let mut s = state.modal.as_mut().map(|m| std::mem::take(&mut m.common))?;
    let (known, unnamed) = (s.known(), s.said.as_ref().map_or(0, |s| s.unnamed));
    let all = s.all;
    let order = s.order(&data.friends);
    let width = ui.available_width();
    let cols = columns(width);
    let w = (width - GAP * (cols - 1) as f32) / cols as f32;
    let shown = if all { order.len() } else { order.len().min(FIRST * cols) };
    // (As many places as VRChat counts, so that what is under them stays where it is when they come.)
    let coming = if known == Known::Coming && order.is_empty() { (count.unwrap_or(cols as u32) as usize).clamp(1, FIRST * cols) } else { 0 };
    let rows = (shown + coming).div_ceil(cols);
    let note = words(known, !order.is_empty()).map(|text| {
        let txt = Txt::new(text, 13.0).color(theme::fg_3()).line_height(18.0);
        ui.painter().layout_job(txt.job(if coming > 0 { width } else { width - 52.0 }))
    });
    // (While they are read it is a line beside the heading's own; else a plate, as the other sections have.)
    let note_h = note.as_ref().map_or(0.0, |g| if coming > 0 { g.size().y + 10.0 } else { g.size().y.max(18.0) + 34.0 + if rows > 0 { GAP } else { 0.0 } });
    let more = shown < order.len();
    let last = if more || (unnamed > 0 && !order.is_empty()) { MORE_H } else { 0.0 };
    let (mut open, mut press_all) = (None, false);
    entrance.section(ui, HEAD_H + note_h + (rows as f32 * (CHIP_H + GAP) - GAP).max(0.0) + last, &mut |ui, r| {
        let p = ui.painter().clone();
        let y = r.top() + 6.0;
        let caption = widgets::text(&p, pos2(r.left(), y), Align2::LEFT_CENTER, &Txt::new(orbiters_ui::retro::caps(tr("Friends in common")), 13.0).weight(weight::SEMIBOLD).color(theme::fg_2()));
        if !order.is_empty() {
            let n = widgets::text(&p, pos2(caption.right() + 8.0, y), Align2::LEFT_CENTER, &Txt::new(order.len().to_string(), 13.0).color(theme::fg_3()));
            if known == Known::Coming {
                widgets::text_truncated(&p, pos2(n.right() + 12.0, y), Align2::LEFT_CENTER, &Txt::new(tr("Reading the rest…"), 12.0).color(theme::fg_3()), r.right() - n.right() - 12.0);
            }
        }
        let mut top = r.top() + HEAD_H;
        if let Some(galley) = &note {
            if coming > 0 {
                p.galley(pos2(r.left(), top), galley.clone(), theme::fg_3());
            } else {
                let plate = Rect::from_min_size(pos2(r.left(), top), vec2(r.width(), galley.size().y.max(18.0) + 34.0));
                widgets::frame(&p, plate, 12.0, theme::white(0.035));
                let glyph = match known { Known::NotShared => icons::LOCK_SIMPLE, Known::All => icons::USERS, _ => icons::INFO };
                widgets::icon(&p, pos2(plate.left() + 20.0, plate.center().y), glyph, 15.0, theme::fg_3());
                p.galley(pos2(plate.left() + 38.0, plate.center().y - 0.5 * galley.size().y), galley.clone(), theme::fg_3());
            }
            top += note_h;
        }
        let area = Rect::from_min_max(pos2(r.left(), top), r.max);
        let place = |k: usize| Rect::from_min_size(area.min + vec2((k % cols) as f32 * (w + GAP), (k / cols) as f32 * (CHIP_H + GAP)), vec2(w, CHIP_H));
        for k in 0..coming {
            shimmer(&p, place(k), CHIP_H * 0.5);
        }
        // Those in view, and one row more at both ends, so that Tab finds the next one there.
        for k in in_view(ui.clip_rect(), area, cols, shown) {
            let f = &data.friends[order[k]];
            let id = Id::unique(("launcher-common", person, &f.id));
            let resp = person_chip_at(ui, state, place(k), &f.id, &f.name, &f.look.icon, Some(f), id);
            if resp.gained_focus() {
                resp.scroll_to_me(None);
            }
            if widgets::activated(&resp) {
                open = Some((f.id.clone(), f.name.clone(), resp.rect));
            }
        }
        let mut x = r.left();
        let y = r.bottom() - 16.0;
        if more {
            let label = orbiters_i18n::tr!("Show all {count}", count = order.len());
            let b = Button::new(&label).icon(icons::CARET_DOWN).variant(Variant::Ghost).size(widgets::Size::Sm).id_salt(("launcher-common-all", person));
            let bw = b.desired_width(ui);
            press_all = b.show_at(ui, Rect::from_min_size(pos2(x, y - 16.0), vec2(bw, 32.0))).clicked();
            x += bw + 12.0;
        }
        if unnamed > 0 && !order.is_empty() {
            let said = tr_n("{count} more whom VRChat does not name", "{count} more whom VRChat does not name", u64::from(unnamed));
            widgets::text_truncated(&p, pos2(x, y), Align2::LEFT_CENTER, &Txt::new(said, 12.5).color(theme::fg_3()), r.right() - x);
        }
    });
    s.all |= press_all;
    if let Some(m) = state.modal.as_mut() {
        m.common = s;
    }
    open
}

/// Which of `n` cells in rows of `cols` from the top of `area` on are seen through `clip`, with a row more at both ends.
fn in_view(clip: Rect, area: Rect, cols: usize, n: usize) -> std::ops::Range<usize> {
    let row = |y: f32| ((y - area.top()) / (CHIP_H + GAP)).max(0.0);
    let (first, last) = (row(clip.top()).floor() as usize, row(clip.bottom()).ceil() as usize);
    let to = ((last + 1) * cols).min(n);
    (first.saturating_sub(1) * cols).min(to)..to
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screenshot::b1329_common::list;
    use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Shape};
    use std::sync::Arc;

    /// A profile over Home, and what is drawn of it.
    struct Window {
        ctx: egui::Context,
        ctl: crate::backend::Ctl,
        snap: crate::state::Snapshot,
        state: State,
        who: String,
        t: f64,
    }

    impl Window {
        fn open(said: InCommon, all: bool) -> Self {
            let ctx = egui::Context::default();
            orbiters_ui::install(&ctx);
            let mut state = State::default();
            state.set_data(Arc::new(list(400)));
            let who = state.data.friends[0].id.clone();
            state.open_profile(&ctx, &who, Rect::from_min_size(pos2(10.0, 10.0), vec2(200.0, 50.0)));
            state.stand_in_common(said, all);
            let mut w = Self { ctx, ctl: Arc::new(crate::screenshot::Still), snap: crate::state::Snapshot::new(Default::default()), state, who, t: 0.0 };
            for _ in 0..90 {
                w.frame(vec![]);
            }
            w
        }

        /// The words drawn.
        fn frame(&mut self, events: Vec<Event>) -> Vec<String> {
            fn words(shape: &Shape, out: &mut Vec<String>) {
                match shape {
                    Shape::Text(t) => out.push(t.galley.job.text.clone()),
                    Shape::Vec(v) => v.iter().for_each(|s| words(s, out)),
                    _ => {}
                }
            }
            self.t += 1.0 / 60.0;
            let mut toasts = orbiters_ui::toast::Toasts::default();
            let input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 900.0))), time: Some(self.t), events, ..Default::default() };
            let (ctl, snap, state) = (&self.ctl, &self.snap, &mut self.state);
            let mut out = self.ctx.run_ui(input, |ui| {
                let page = ui.max_rect();
                let mut cx = Cx { ctl, snap, toasts: &mut toasts, entered: 0.0, visit: 1, windowed: true, gpu: None, top: 0.0, go: None };
                super::super::person_over(ui, &mut cx, state, page);
            });
            out.textures_delta.clear();
            let mut said = Vec::new();
            out.shapes.iter().for_each(|s| words(&s.shape, &mut said));
            said
        }

        fn chip(&self, friend: &str) -> Option<Rect> {
            self.ctx.read_response(Id::unique(("launcher-common", self.who.as_str(), friend))).map(|r| r.rect)
        }
    }

    fn some(n: usize, known: Known) -> InCommon {
        InCommon { with: list(400).friends[1..=n].iter().map(|f| f.id.clone()).collect(), known, unnamed: 0 }
    }

    /// Nobody, nobody who can be known, and nobody yet are three different things.
    #[test]
    fn none_unknown_and_still_read_are_told_apart() {
        let all = [Known::All, Known::NotShared, Known::Coming].map(|k| words(k, false).unwrap());
        for (i, known) in [Known::All, Known::NotShared, Known::Coming].into_iter().enumerate() {
            let said = Window::open(some(0, known), false).frame(vec![]);
            assert_eq!(all.map(|w| said.iter().any(|s| s == w)), [0, 1, 2].map(|k| k == i), "{known:?}");
        }
    }

    /// A press on somebody opens that one's profile, over the one it was in.
    #[test]
    fn a_press_opens_that_friends_profile() {
        let mut w = Window::open(some(7, Known::All), false);
        let friend = w.state.data.friends[5].id.clone();
        let at = w.chip(&friend).expect("on show").center();
        let button = |pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        w.frame(vec![Event::PointerMoved(at)]);
        w.frame(vec![button(true)]);
        w.frame(vec![button(false)]);
        assert_eq!(w.state.modal.as_ref().map(|m| (m.id.clone(), m.closing.is_some())), Some((friend, false)));
        assert_eq!(w.state.leaving.as_ref().map(|m| m.id.clone()), Some(w.who.clone()));
    }

    /// Of hundreds only those in view are laid out.
    #[test]
    fn of_hundreds_only_those_in_view_are_laid_out() {
        let w = Window::open(some(390, Known::All), true);
        let n = w.state.data.friends.iter().filter(|f| w.chip(&f.id).is_some()).count();
        assert!((10..90).contains(&n), "{n}");
    }
}
