//! One instance shared with someone, inside their profile (batch 1260, owner: "when clicking on an instance in the instance
//! history, make it show the instance detail in the modal instead of leaving it"): which one it was, when and how long, who else was
//! there, and the ways on from it. It takes the place of what is read about them, with a way back to where that was; their card
//! stays beside it. History is one of its buttons.

use super::{access_icon, access_name, cover_uv, flying, modal, region_tag, together, Cx, State};
use crate::pages::{history::stay_length, in_dashboard, Go, Job};
use egui::{pos2, vec2, Align2, Color32, CursorIcon, Id, Rect, Response, Sense, Ui};
use orbiters_core::launcher::Friend;
use orbiters_core::social::shared::{self, Present, SharedVisit};
use orbiters_i18n::tr;
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, Size, Variant};
use orbiters_ui::{icons, paint};
use std::sync::Arc;

const PICTURE: egui::Vec2 = vec2(208.0, 117.0);
/// People shown before "Show all".
const FIRST: usize = 24;
/// People read of one visit.
const MOST: usize = 200;
pub(super) const CHIP_H: f32 = 36.0;
const CHIP_FACE: f32 = 26.0;

/// The instance on show.
pub(super) struct View {
    pub(super) visit: SharedVisit,
    since: f64,
    all: bool,
    there: Option<Job<Result<Arc<Vec<Present>>, ()>>>,
    sample: Option<Arc<Vec<Present>>>,
}

impl View {
    pub(super) fn new(visit: SharedVisit, since: f64) -> Self {
        Self { visit, since, all: false, there: None, sample: None }
    }

    /// Screenshots: who was there.
    pub(super) fn with(mut self, people: Vec<Present>) -> Self {
        self.sample = Some(Arc::new(people));
        self
    }
}

/// Who was there, as History has it.
#[derive(Clone)]
enum There {
    /// The visit's end is not known, so neither is who was there.
    Unknown,
    Reading,
    Failed,
    People(Arc<Vec<Present>>),
}

fn there(state: &mut State, ctx: &egui::Context) -> There {
    let still = cfg!(test) || state.now_fixed.is_some();
    let Some(modal) = state.modal.as_mut() else { return There::Unknown };
    let account = modal.account.clone().filter(|a| orbiters_core::vrchat_accounts::is_user_id(a));
    let Some(view) = modal.visit.as_mut() else { return There::Unknown };
    if let Some(people) = &view.sample {
        return There::People(people.clone());
    }
    let (Some(end), Some(account), false) = (view.visit.end, account, still) else { return There::Unknown };
    let start = view.visit.start;
    let job = view.there.get_or_insert_with(|| {
        Job::spawn(ctx, move || {
            shared::others(&account, start, end, MOST).map(|(people, _)| Arc::new(people)).map_err(|e| {
                orbiters_core::log_warn!("social: reading who was in an instance failed ({e})", e = e); // i18n: not shown
            })
        })
    });
    match job.poll() {
        Some(Ok(people)) => return There::People(people.clone()),
        Some(Err(())) => return There::Failed,
        None => {}
    }
    if job.running() { There::Reading } else { There::Failed }
}

/// When it was: the day, from when, and until when where that is known.
fn when(visit: &SharedVisit, now: u64) -> String {
    let start = visit.start.max(0) as u64;
    let from = format!("{} · {}", crate::pages::videos::day(start, now).1, crate::words::local_clock(start));
    match visit.end {
        Some(end) => format!("{from} – {}", crate::words::local_clock(end.max(0) as u64)),
        None => from,
    }
}

/// The instance's number, as VRChat shows it.
fn number(instance: &str) -> Option<String> {
    let n = instance.split('~').next().unwrap_or_default();
    (!n.is_empty()).then(|| format!("#{n}"))
}

/// The instance, in the profile's one scroll.
pub(super) fn show(ui: &mut Ui, cx: &mut Cx, state: &mut State, person: &Friend, clock: f64) {
    let ctx = ui.ctx().clone();
    let Some((visit, since, all)) = state.modal.as_ref().and_then(|m| m.visit.as_ref()).map(|v| (v.visit.clone(), v.since, v.all)) else { return };
    let people = there(state, &ctx);
    let now = state.now().max(0) as u64;
    let k = anim::spring_from(&ctx, Id::unique(("launcher-visit", since.to_bits())), [0.0], [1.0], Spring::SOFT)[0];
    ui.multiply_opacity(k.clamp(0.0, 1.0));
    ui.spacing_mut().item_spacing.y = 0.0;

    if Button::new(tr("Back")).icon(icons::ARROW_LEFT).variant(Variant::Ghost).size(Size::Sm).id_salt("launcher-visit-back").show(ui).clicked() {
        close(state);
        return;
    }
    ui.add_space(10.0 + 10.0 * (1.0 - k).max(0.0));

    // Which one it was.
    let (head, _) = ui.allocate_exact_size(vec2(ui.available_width(), PICTURE.y), Sense::hover());
    let p = ui.painter().clone();
    let wide = head.width() >= 420.0;
    let picture = Rect::from_min_size(head.min, if wide { PICTURE } else { PICTURE * 0.68 });
    match together::picture(state, &visit) {
        Some(t) => paint::squircle_texture(&p, picture, [theme::squircle(14.0); 4], t.id(), cover_uv(t.size_vec2(), picture.size()), Color32::WHITE),
        None => {
            widgets::frame(&p, picture, 14.0, theme::white(0.05));
            widgets::icon(&p, picture.center(), icons::GLOBE, 28.0, theme::fg_4());
        }
    }
    let x = picture.right() + 18.0;
    let room = head.right() - x;
    let name = if visit.place.world_name.is_empty() { tr("A world").to_string() } else { visit.place.world_name.clone() };
    let mut job = Txt::new(name, 20.0).weight(weight::SEMIBOLD).line_height(26.0).job(room);
    job.wrap.max_rows = 2;
    let title = p.layout_job(job);
    let mut y = head.top() + 6.0;
    p.galley(pos2(x, y), title.clone(), theme::fg());
    y += title.size().y + 16.0;
    widgets::icon(&p, pos2(x + 7.0, y), access_icon(visit.place.access), 14.0, theme::fg_3());
    let mut kind = access_name(visit.place.access).to_string();
    if !visit.place.region.is_empty() {
        kind = format!("{kind} · {}", region_tag(&visit.place.region));
    }
    if let Some(n) = number(&visit.place.instance_id) {
        kind = format!("{kind} · {n}");
    }
    widgets::text_truncated(&p, pos2(x + 21.0, y), Align2::LEFT_CENTER, &Txt::new(kind, 13.5).color(theme::fg_2()), room - 21.0);
    ui.add_space(14.0);

    // The ways on from it. (The dashboard's Home has no page for the first and the last.)
    let mut go = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
        let place = &visit.place;
        let named = orbiters_core::vrchat_log::is_world_id(&place.world_id);
        if named && !in_dashboard() && Button::new(tr("Select for launch")).icon(icons::PLAY).variant(Variant::Secondary).size(Size::Sm).show(ui).clicked() {
            // (As History's: a new instance of the world where this one is none a link joins.)
            let there = orbiters_core::vrchat_launch::is_destination(&place.world_id, &place.instance_id);
            go = Some(Go::Visit { world_id: place.world_id.clone(), new: !there, instance: if there { place.instance_id.clone() } else { String::new() }, name: place.world_name.clone() });
        }
        if named && Button::new(tr("World page")).icon(icons::GLOBE_HEMISPHERE_WEST).variant(Variant::Secondary).size(Size::Sm).show(ui).clicked() {
            go = Some(Go::FriendWorld { id: place.world_id.clone(), name: place.world_name.clone() });
        }
        if !in_dashboard() && Button::new(tr("Open in History")).icon(icons::CLOCK_COUNTER_CLOCKWISE).variant(Variant::Ghost).size(Size::Sm).show(ui).clicked() {
            state.open_shared(cx, &visit);
        }
    });
    if let Some(go) = go {
        cx.go = Some(go);
        modal::leave(cx, state, clock);
    }
    if state.modal.is_none() {
        return;
    }
    ui.add_space(18.0);

    let mut facts = vec![(icons::CALENDAR_BLANK, tr("When"), when(&visit, now))];
    if let Some(end) = visit.end.filter(|e| *e > visit.start) {
        facts.push((icons::CLOCK, tr("You were there"), stay_length((end - visit.start) as u64)));
    }
    let together = visit.seconds.filter(|s| *s > 0).map_or_else(|| tr("Not recorded").to_string(), |s| stay_length(s as u64));
    facts.push((icons::USERS, tr("Time together"), together));
    let rows = facts.len().div_ceil(modal::fact_columns(ui.available_width(), facts.len()));
    let (grid, _) = ui.allocate_exact_size(vec2(ui.available_width(), rows as f32 * 50.0 - 6.0), Sense::hover());
    modal::fact_grid(ui, &visit.place.world_id, grid, &facts);
    ui.add_space(20.0);

    // Who else was there: friends first, then who stayed the longest.
    let line = |ui: &mut Ui, text: &str| {
        let g = ui.painter().layout_job(Txt::new(text, 13.0).color(theme::fg_3()).job(ui.available_width()));
        let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
        ui.painter().galley(r.min, g, theme::fg_3());
    };
    let people = match people {
        There::Unknown => return,
        There::People(people) => people,
        other => {
            head_line(ui, None);
            let failed = matches!(other, There::Failed);
            return line(ui, if failed { tr("Your History could not be read.") } else { tr("Reading your History…") });
        }
    };
    let data = state.data.clone();
    let mut others: Vec<(&Present, Option<&Friend>)> = people
        .iter()
        .filter(|p| p.id != person.id && data.me.as_ref().is_none_or(|m| m.id != p.id))
        .map(|p| (p, data.friend(&p.id)))
        .filter(|(p, f)| f.is_some() || !p.name.trim().is_empty())
        .collect();
    others.sort_by_key(|(_, f)| f.is_none());
    head_line(ui, Some(others.len()));
    if others.is_empty() {
        return line(ui, tr("Nobody else that your History knows of."));
    }
    let shown = if all { others.len() } else { others.len().min(FIRST) };
    let mut open = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
        for (p, friend) in &others[..shown] {
            let name = friend.map_or(p.name.as_str(), |f| f.name.as_str());
            let resp = person_chip(ui, state, &p.id, name, friend.map_or("", |f| f.look.icon.as_str()), None, "launcher-visit-person");
            let resp = resp.on_hover_text(orbiters_i18n::tr!("{length} there", length = stay_length(p.seconds.max(0) as u64)));
            if widgets::activated(&resp) {
                open = Some((p.id.clone(), name.to_string(), resp.rect));
            }
        }
    });
    if shown < others.len() {
        ui.add_space(8.0);
        let label = orbiters_i18n::tr!("Show all {count}", count = others.len());
        if Button::new(&label).icon(icons::CARET_DOWN).variant(Variant::Ghost).size(Size::Sm).id_salt("launcher-visit-all").show(ui).clicked() {
            if let Some(v) = state.modal.as_mut().and_then(|m| m.visit.as_mut()) {
                v.all = true;
            }
        }
    }
    if let Some((id, name, from)) = open {
        state.open_person(&ctx, cx, &id, &name, from);
    }
}

fn head_line(ui: &mut Ui, count: Option<usize>) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
    let p = ui.painter();
    let y = r.top() + 9.0;
    let t = widgets::text(p, pos2(r.left(), y), Align2::LEFT_CENTER, &Txt::new(orbiters_ui::retro::caps(tr("Who else was there")), 13.0).weight(weight::SEMIBOLD).color(theme::fg_2()));
    if let Some(n) = count.filter(|n| *n > 0) {
        widgets::text(p, pos2(t.right() + 7.0, y), Align2::LEFT_CENTER, &Txt::new(n.to_string(), 12.0).weight(weight::MEDIUM).color(theme::fg_3()));
    }
}

/// Back to what is read about them, where it was left.
pub(super) fn close(state: &mut State) -> bool {
    state.modal.as_mut().is_some_and(|m| m.visit.take().is_some())
}

/// Someone as their picture and name, to press: `there` puts their status on the picture.
pub(super) fn person_chip(ui: &mut Ui, state: &mut State, id: &str, name: &str, icon: &str, there: Option<&Friend>, salt: &str) -> Response {
    let w = widgets::text_size(ui, &chip_name(name)).x.min(170.0);
    let (r, _) = ui.allocate_exact_size(vec2(CHIP_FACE + w + 24.0, CHIP_H), Sense::hover());
    person_chip_at(ui, state, r, id, name, icon, there, Id::unique((salt, id)))
}

fn chip_name(name: &str) -> Txt {
    Txt::new(name, 13.0).weight(weight::MEDIUM)
}

/// [`person_chip`] in `r`, which is [`CHIP_H`] high: a name longer than it is cut.
#[allow(clippy::too_many_arguments)]
pub(super) fn person_chip_at(ui: &mut Ui, state: &mut State, r: Rect, id: &str, name: &str, icon: &str, there: Option<&Friend>, salt: Id) -> Response {
    const FACE: f32 = CHIP_FACE;
    let (txt, w) = (chip_name(name), r.width() - FACE - 24.0);
    let resp = ui.interact(r, salt, Sense::click());
    widgets::note_control(ui.ctx(), name, r, true);
    let hover = anim::toggle(ui.ctx(), resp.id.with("hover"), resp.hovered() || resp.has_focus(), Spring::SNAPPY);
    let p = ui.painter().clone();
    let mut taking = orbiters_ui::shared::source(&p, resp.id, Some(flying::who(id)), r);
    let fill = theme::white(0.045 + 0.06 * hover);
    taking.ground(&p, orbiters_ui::shared::Ground { rect: r, radius: CHIP_H * 0.5, fill, round: true }, |p| {
        p.rect_filled(r, theme::radius(CHIP_H * 0.5), fill);
    });
    let face = Rect::from_center_size(pos2(r.left() + 5.0 + FACE * 0.5, r.center().y), vec2(FACE, FACE));
    let picture = state.face(icon, id);
    taking.part(flying::FACE, &p, |p| {
        widgets::avatar(p, face, picture.as_ref(), name);
        face
    });
    if let Some(f) = there {
        taking.part(flying::DOT, &p, |p| flying::dot(p, face.right_bottom() - vec2(3.5, 3.5), 4.0, 4.0, Color32::TRANSPARENT, f));
    }
    taking.text(flying::NAME, &p, pos2(face.right() + 8.0, r.center().y), Align2::LEFT_CENTER, &txt, w + 1.0);
    taking.done(&p);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_core::launcher::Whereabouts;

    /// Pressed in the profile, an instance shows there: the profile stays open, Escape goes back to it, and again closes it; nothing
    /// leaves for History.
    #[test]
    fn an_instance_is_looked_at_inside_the_profile() {
        let ctx = egui::Context::default();
        let ctl: crate::backend::Ctl = Arc::new(crate::screenshot::Still);
        let mut snap = crate::state::Snapshot::new(Default::default());
        *snap.launcher = orbiters_core::launcher::sample();
        let mut toasts = orbiters_ui::toast::Toasts::default();
        let mut state = State::default();
        state.set_data(Arc::new(orbiters_core::launcher::sample()));
        let friend = state.data.friends[0].clone();
        state.open_profile(&ctx, &friend.id, Rect::from_min_size(pos2(10.0, 10.0), vec2(200.0, 50.0)));
        let Whereabouts::World(place) = friend.whereabouts else { unreachable!() };
        let visit = SharedVisit { place, start: 1_794_000_000, end: Some(1_794_003_600), seconds: Some(1_200) };
        let there = vec![Present { id: "usr_00000000-0000-4000-8000-000000000999".into(), name: "River".into(), seconds: 900 }];
        state.stand_in_visit(visit, there, 0.0);
        let mut frame = |state: &mut State, events: Vec<egui::Event>| {
            let mut go = None;
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 900.0))), events, ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                let page = ui.max_rect();
                let mut cx = Cx { ctl: &ctl, snap: &snap, toasts: &mut toasts, entered: 0.0, visit: 1, windowed: true, gpu: None, top: 0.0, go: None };
                super::super::person_over(ui, &mut cx, state, page);
                go = cx.go;
            });
            out.textures_delta.clear();
            assert_eq!(go, None);
        };
        let escape = || vec![egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }];
        let looking = |s: &State| (s.modal_open().is_some(), s.modal.as_ref().is_some_and(|m| m.visit.is_some()));
        frame(&mut state, vec![]);
        assert_eq!(looking(&state), (true, true));
        frame(&mut state, escape());
        assert_eq!(looking(&state), (true, false), "back to the profile");
        frame(&mut state, escape());
        assert_eq!(looking(&state).0, false);
    }

    #[test]
    fn an_instance_has_the_number_vrchat_shows() {
        assert_eq!(number("48210~friends(usr_a)~region(eu)").as_deref(), Some("#48210"));
        assert_eq!(number("club").as_deref(), Some("#club"));
        assert_eq!(number(""), None);
    }
}
