//! The page's OSC tab (batch 1237): the computer's routes, what a program or the avatar says sent on to others. Each is a row that
//! opens in place into its blocks and the values that pass through it; New route and Edit open [`super::osc_editor`]. The routes run in
//! the service (`controller/osc_routes.rs`), whoever is signed in; their values are asked for only while this shows.
//!
//! The tab is there once a route is; before, it is opened from Settings, VRChat and OSC, or the window's search ([`open`]).

use super::draw::{self, Tint};
pub use super::osc_editor::{Block, Editor};
use super::undo;
use crate::osc_routes_view::{holder, Command, Shown, State as Goes};
use crate::pages::{header, Cx, Job};
use egui::{pos2, vec2, Align2, Color32, Rect, Sense, Ui, UiBuilder};
use orbiters_i18n::{tr, tr_ctx, tr_n};
use orbiters_n4n0_core::routes::engine::Live;
use orbiters_n4n0_core::routes::{lights, midi::What, From, How, Place, Reach, Route, Wire};
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::icons;
use orbiters_ui::popup::{self, Item};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, Variant};
use std::path::PathBuf;

/// How often the values are asked for again, on show.
const AGAIN: f64 = 1.0;
/// Values shown of a route opened.
const VALUES: usize = 6;
const TEXT_X: f32 = draw::PAIR_W + 16.0;
const ROW_H: f32 = 72.0;
const BLOCK_H: f32 = 64.0;
const LINE_H: f32 = 28.0;

#[derive(Default)]
pub struct Tab {
    asked: Option<f64>,
    /// The route opened in its row.
    opened: Option<u64>,
    /// The press that made a route: opened once the service kept it.
    made: Option<u64>,
    pub(super) editor: Option<Editor>,
    pub(super) serial: u64,
    picking: Job<Option<PathBuf>>,
}

impl Tab {
    /// A route opened in its row (screenshots, tests).
    pub fn stage(&mut self, id: u64) {
        self.opened = Some(id);
    }

    /// The editor on a route, or on one being made (screenshots, tests).
    pub fn stage_editor(&mut self, origin: Rect, route: Option<Route>) -> &mut Editor {
        self.serial += 1;
        let route = route.unwrap_or_else(|| starters().swap_remove(0).2);
        self.editor.insert(Editor::new(self.serial, origin, route, None))
    }

    pub(super) fn left(&mut self) {
        self.asked = None;
    }
}

fn wanted() -> egui::Id {
    egui::Id::unique("automation-osc-open")
}

/// Asks the window to show this tab, whether there is a route or not.
pub fn open(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(wanted(), true));
    ctx.request_repaint();
}

/// Whether that was just asked.
pub fn take_open(ctx: &egui::Context) -> bool {
    ctx.data_mut(|d| d.remove_temp::<bool>(wanted())).is_some()
}

/// Whether there is something to show without being asked.
pub fn any(snap: &crate::state::Snapshot) -> bool {
    let st = &snap.osc_routes;
    !(st.routes.is_empty() && st.newer.is_empty()) || st.problem.is_some()
}

/// The line under the page's title.
pub fn says(snap: &crate::state::Snapshot) -> String {
    let st = &snap.osc_routes;
    let on = st.routes.iter().filter(|r| r.state.runs()).count();
    if on == 0 {
        return if st.routes.is_empty() { tr("Send what one program says to another, or to your avatar") } else { tr("No route runs now") }.into();
    }
    match snap.osc_routes_live.iter().map(|l| l.rate).sum() {
        0 => tr_n("{count} route runs, also with this window closed", "{count} routes run, also with this window closed", on as u64),
        rate => format!("{} · {}", tr_n("{count} route runs", "{count} routes run", on as u64), a_second(rate)),
    }
}

fn a_second(rate: u32) -> String {
    tr_n("{count} message a second", "{count} messages a second", u64::from(rate))
}

pub fn actions<'a>(snap: &crate::state::Snapshot) -> Vec<header::Action<'a>> {
    let st = &snap.osc_routes;
    let mut out = Vec::new();
    if st.all_muted || st.routes.iter().any(|r| r.state.runs()) {
        let (label, glyph) = if st.all_muted { (tr("Unmute all"), icons::SPEAKER_HIGH) } else { (tr("Mute all"), icons::SPEAKER_X) };
        out.push(header::Action::new("mute-all", label, glyph));
    }
    out.push(header::Action::new("new", tr("New route"), icons::PLUS).primary());
    out
}

/// What a press asks for, done once the tab is drawn.
enum Do {
    Ask(Command),
    Open(Option<u64>),
    Edit(Box<Route>, Rect, Option<Block>),
    Delete(u64, String),
    File,
}

pub(super) fn from_glyph(from: &From) -> &'static str {
    match from {
        From::Avatar => icons::PERSON_ARMS_SPREAD,
        From::Port { others: true, .. } => icons::DEVICE_MOBILE,
        From::Port { .. } => icons::BROADCAST,
        From::Midi { .. } => icons::DOTS_NINE,
        From::Lights { .. } => icons::LIGHTBULB,
        From::Wire(_) => icons::LINK_SIMPLE,
    }
}

pub(super) fn to_glyph(place: &Place) -> &'static str {
    match place {
        Place::Avatar => icons::PERSON_ARMS_SPREAD,
        Place::Port { .. } => icons::DESKTOP,
        Place::Device { .. } => icons::DEVICE_MOBILE,
        Place::Midi { .. } => icons::DOTS_NINE,
        Place::Lights { .. } => icons::LIGHTBULB,
        Place::Wire(_) => icons::LINK_SIMPLE,
    }
}

/// A block's two lines: what it is, and the rest under it.
pub(super) fn from_says(r: &Route) -> (String, String) {
    let only = r.only.trim();
    let which = match &r.from {
        _ if only.is_empty() => tr("everything").to_string(),
        From::Midi { .. } => control(only),
        From::Lights { .. } if only.parse::<u16>().is_ok() => orbiters_i18n::tr!("channel {number}", number = only),
        _ => orbiters_i18n::tr!("only {what}", what = only),
    };
    let which = match r.from {
        From::Port { others: true, .. } | From::Lights { others: true, .. } | From::Wire(Wire { to: None, others: true, .. }) => format!("{which} · {}", tr("other devices too")),
        _ => which,
    };
    (r.from.says(), which)
}

/// "Knob 7" of `1/control/7`, or the address as it is written.
fn control(path: &str) -> String {
    let full = if path.starts_with('/') { path.to_string() } else { format!("/midi/{path}") }; // i18n: not shown (an OSC address)
    What::of(&full).map_or_else(|| path.into(), |(_, what)| what.says())
}

pub(super) fn change_says(r: &Route) -> (String, String) {
    let mut all = r.change.says();
    if all.is_empty() {
        return (tr("Nothing changes").into(), tr("sent as it comes").into());
    }
    let first = all.remove(0);
    let mut chars = first.chars();
    let first: String = chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default();
    (first, all.join(" · "))
}

pub(super) fn to_says(place: &Place, path: &str) -> (String, String) {
    let path = path.trim();
    let name = if path.is_empty() { tr("under the same name").to_string() } else { orbiters_i18n::tr!("as {name}", name = path) };
    match place {
        Place::Avatar => (tr("My avatar").into(), name),
        Place::Port { port } => (orbiters_i18n::tr!("Port {port}", port = port), name),
        Place::Device { ip, port } => (orbiters_i18n::tr!("Port {port}", port = port), format!("{ip} · {name}")),
        Place::Midi { .. } => (place.says(), if path.is_empty() { name } else { control(path) }),
        Place::Lights { to, .. } => {
            let which = if path.parse::<u16>().is_ok() { orbiters_i18n::tr!("channel {number}", number = path) } else { name };
            let there = match to {
                Reach::Here => return (place.says(), which),
                Reach::Device(ip) => ip.to_string(),
                Reach::All => tr("everyone on your network").to_string(),
            };
            (place.says(), format!("{which} · {there}"))
        }
        Place::Wire(_) => (place.says(), name),
    }
}

/// Those to start with: what it says, its line, the route.
/// A route from a pad or a knob, all of it 0 to 1 as an avatar's parameters are.
fn pads() -> Route {
    let mut r = Route::new(From::Midi { name: String::new() }, Place::Avatar);
    r.change.scale = Some(orbiters_n4n0_core::routes::Scale { from: [0.0, 127.0], to: [0.0, 1.0] });
    r
}

fn starters() -> Vec<(&'static str, &'static str, Route)> {
    let avatar = Route::new(From::Avatar, Place::Port { port: 0 });
    let port = |to| Route::new(From::Port { port: 0, others: false, only: None }, to);
    let mut lamps = Route::new(From::Avatar, Place::Lights { how: How::ArtNet, universe: 0, to: Reach::Here });
    lamps.change.scale = Some(orbiters_n4n0_core::routes::Scale { from: [0.0, 1.0], to: [0.0, 255.0] });
    let mut all = vec![
        (tr("My avatar to a program"), tr("Lights, music or a mixer follow what your avatar does."), avatar),
        (tr("A program to my avatar"), tr("What it says becomes your avatar’s parameters, under the names they have."), port(Place::Avatar)),
        (tr("A program to another"), tr("One port heard by several programs, each under the names it knows."), port(Place::Port { port: 0 })),
        (tr("My avatar to stage lights"), tr("A light follows a parameter, over Art-Net or sACN."), lamps),
    ];
    if cfg!(any(windows, target_os = "macos")) {
        all.push((tr("A MIDI knob to my avatar"), tr("Turn a knob or press a pad, and a parameter follows."), pads()));
    }
    all
}

/// A route being made, from the header's button.
pub(super) fn new(tab: &mut Tab, at: Rect) {
    tab.serial += 1;
    let route = starters().swap_remove(1).2;
    tab.editor = Some(Editor::new(tab.serial, at, route, None));
}

pub(super) fn show(ui: &mut Ui, cx: &Cx, mut index: usize, tab: &mut Tab, gone: &mut Option<undo::Gone>) {
    let ctx = ui.ctx().clone();
    let st = &cx.snap.osc_routes;
    if st.routes.iter().any(|r| r.state.runs()) {
        let t = anim::time(&ctx);
        if tab.asked.is_none_or(|at| t - at >= AGAIN || t < at) {
            tab.asked = Some(t);
            cx.ctl.osc_routes(Command::Watch);
        }
        crate::pages::frame_in(&ctx, AGAIN - (t - tab.asked.unwrap_or(t)));
    }
    if let Some(saved) = st.saved.filter(|s| tab.made == Some(s.token)) {
        (tab.made, tab.opened) = (None, Some(saved.id));
    }
    if let Some(Some(path)) = tab.picking.poll().map(|p| p.take()) {
        cx.ctl.osc_routes(Command::Bring(path.to_string_lossy().into_owned()));
    }
    let mut todo: Vec<Do> = Vec::new();
    if let Some(problem) = &st.problem {
        crate::pages::section(ui, cx, index, icons::BROADCAST, tr("OSC routes"), Some(problem), |_| {});
        index += 1;
    }
    if cx.snap.osc_routes.routes.iter().any(|r| r.route.on && about_avatar(&r.route)) && !cx.snap.settings.osc.enabled {
        crate::pages::section(ui, cx, index, icons::PERSON_ARMS_SPREAD, tr("Your avatar is not heard"), Some(tr("Turn on Action Menu control in Settings, under VRChat and OSC: it is how N4N0 and VRChat talk.")), |_| {});
        index += 1;
    }
    if st.routes.is_empty() && st.newer.is_empty() {
        super::ready_cards(ui, cx, index, tr("Start with one of these"), tr("Press one, choose the ports, and turn it on."), &starters().iter().map(|(title, says, r)| (title.to_string(), says.to_string(), from_glyph(&r.from), to_glyph(&r.to[0].place))).collect::<Vec<_>>(), |i, at| {
            todo.push(Do::Edit(Box::new(starters().swap_remove(i).2), at, None));
        });
    } else {
        crate::pages::card_up_to(ui, cx, f32::INFINITY, index, |ui| {
            ui.add_space(-12.0);
            for (i, shown) in st.routes.iter().enumerate() {
                let live = cx.snap.osc_routes_live.iter().find(|l| l.id == shown.route.id);
                entry(ui, i, shown, live, st.all_muted, tab, &mut todo);
            }
            for (n, (id, name)) in st.newer.iter().enumerate() {
                if let Some(title) = super::kept_row(ui, ("route-newer", *id), if name.is_empty() { tr("A route made with a newer N4N0") } else { name }, n > 0 || !st.routes.is_empty()) {
                    todo.push(Do::Delete(*id, title));
                }
            }
            ui.add_space(-8.0);
        });
    }
    index += 1;
    bring(ui, cx, index, tab, &mut todo);

    let by_key = !todo.is_empty() && ctx.input(|i| i.key_pressed(egui::Key::Enter) || i.key_pressed(egui::Key::Space));
    for d in todo {
        match d {
            Do::Ask(command) => cx.ctl.osc_routes(command),
            Do::Open(id) => tab.opened = id,
            Do::Edit(route, at, block) => {
                tab.serial += 1;
                tab.editor = Some(Editor::new(tab.serial, at, *route, block));
            }
            Do::Delete(id, title) => {
                cx.ctl.osc_routes(Command::Remove(id));
                tab.serial += 1;
                *gone = Some(undo::Gone::new(undo::What::Route, title, String::new(), 1 << 32 | tab.serial, by_key));
            }
            Do::File if !tab.picking.running() => {
                tab.picking = Job::spawn(&ctx, || rfd::FileDialog::new().add_filter("OSCRouter", &["txt", "csv"]).pick_file()); // i18n: not shown (another program's name)
            }
            Do::File => {}
        }
    }
}

/// The editor over the page, whichever tab opened it.
pub(super) fn editor(ui: &mut Ui, cx: &mut Cx, tab: &mut Tab) {
    let Some(e) = tab.editor.as_mut() else { return };
    let kept = e.show(ui, cx);
    if let Some(token) = e.sent() {
        tab.made = Some(token);
    }
    if !kept {
        tab.editor = None;
    }
}

fn about_avatar(r: &Route) -> bool {
    r.from == From::Avatar || r.to.iter().any(|t| t.place == Place::Avatar)
}

/// Why a MIDI device is not heard; `held`: another program has it.
pub(super) fn not_heard(device: &str, held: bool) -> String {
    if held { orbiters_i18n::tr!("Another program has {device}: close it there", device = device) } else { orbiters_i18n::tr!("{device} is not connected", device = device) }
}

/// How a route does, its colour, and whether messages pass.
fn how(shown: &Shown, live: Option<&Live>, all_muted: bool) -> (String, Color32, bool) {
    let r = &shown.route;
    let (quiet, bad) = (theme::fg_3(), theme::DANGER);
    let does = if r.name.trim().is_empty() { None } else { Some(Route { name: String::new(), ..r.clone() }.title()) };
    let with = |says: String| match &does {
        Some(does) => format!("{says} · {does}"),
        None => says,
    };
    match &shown.state {
        _ if r.circled => (tr("Turned itself off: another program sends its messages straight back, in a circle").into(), bad, false),
        Goes::Not(no) => (no.says(), if r.on { bad } else { quiet }, false),
        Goes::Taken { port, program, .. } => (orbiters_i18n::tr!("Port {port} is already used by {program}", port = port, program = holder(program)), bad, false),
        Goes::Device { name, held } => (not_heard(name, *held), theme::WARN, false),
        Goes::Refused { port } => (orbiters_i18n::tr!("This computer did not let N4N0 listen on port {port}", port = port), bad, false),
        Goes::Off => (with(tr("Off").into()), quiet, false),
        Goes::Runs { beside: Some(program) } => {
            let port = match &r.from {
                From::Port { port, .. } | From::Wire(Wire { port, .. }) => *port,
                From::Lights { how, .. } => how.port(),
                From::Avatar | From::Midi { .. } => 0,
            };
            (orbiters_i18n::tr!("{program} came to port {port} too, and may hear nothing while this runs", program = program, port = port), theme::WARN, false)
        }
        Goes::Runs { .. } => {
            let rate = live.map_or(0, |l| l.rate);
            let waits = live.is_some_and(|l| l.waits);
            let says = if waits { tr("Waits for the other side of its connection").into() } else if rate > 0 { a_second(rate) } else if live.is_some_and(|l| l.count > 0) { tr("Quiet now").into() } else { tr("Nothing has come yet").into() };
            let muted = r.muted || all_muted;
            (with(if muted { format!("{} · {says}", tr_ctx("osc route", "Muted")) } else { says }), quiet, rate > 0 && !muted)
        }
    }
}

/// A route: its two tiles, its name, how it does, Mute, its switch and its menu. Pressed, it opens in place.
fn entry(ui: &mut Ui, i: usize, shown: &Shown, live: Option<&Live>, all_muted: bool, tab: &mut Tab, todo: &mut Vec<Do>) {
    let ctx = ui.ctx().clone();
    let r = &shown.route;
    let width = ui.available_width();
    let open = tab.opened == Some(r.id);
    let (says, ink, passes) = how(shown, live, all_muted);
    let wrong = ink == theme::DANGER;
    let wide = width >= 560.0;
    // What helps now: another port where this one is taken, to keep it on where it turned itself off, else Mute.
    let free = match &shown.state { Goes::Taken { free: Some(free), .. } => Some(*free), _ => None };
    let label = free.map(|p| orbiters_i18n::tr!("Use port {port}", port = p));
    let button = match &label {
        Some(label) => Some(Button::new(label).variant(Variant::Secondary).id_salt(("route-port", r.id))),
        None if r.circled => Some(Button::new(tr_ctx("osc route", "Keep it on")).variant(Variant::Secondary).id_salt(("route-keep-on", r.id))),
        None if wide && r.on && shown.state.runs() => Some(Button::new(if r.muted { tr_ctx("osc route", "Unmute") } else { tr_ctx("osc route", "Mute") }).icon(if r.muted { icons::SPEAKER_HIGH } else { icons::SPEAKER_X }).variant(Variant::Secondary).enabled(!all_muted).id_salt(("route-mute", r.id))),
        None => None,
    };
    let button_w = button.as_ref().map_or(0.0, |b| b.desired_width(ui));
    // Beside its switch where there is room, else under the text.
    let under = button.is_some() && !wide;
    let controls = 108.0 + if button_w > 0.0 && !under { button_w + 16.0 } else { 0.0 };
    let dot = if shown.state.runs() && ink == theme::fg_3() { 14.0 } else { 0.0 };
    let text_w = (width - controls - TEXT_X).max(110.0);
    let inks = if r.on || wrong { theme::fg() } else { theme::fg_3() };
    let title = ui.painter().layout_job({
        let mut job = Txt::new(r.title(), 14.5).weight(weight::SEMIBOLD).color(inks).line_height(21.0).job(text_w);
        job.wrap.max_rows = 2;
        job
    });
    let line = ui.painter().layout_job(Txt::new(super::kept_together(&says), 12.5).color(ink).line_height(18.0).job(text_w - dot));
    let text_h = title.size().y + 2.0 + line.size().y;
    let head = (text_h + 30.0).max(ROW_H) + if under { 44.0 } else { 0.0 };
    let id = ui.scope_id().with(("route-row", r.id));
    let t = anim::spring_from(&ctx, id.with("open"), [if open { 1.0 } else { 0.0 }], [if open { 1.0 } else { 0.0 }], Spring::EXPAND)[0].max(0.0);
    let known = ctx.data(|d| d.get_temp::<f32>(id.with("body-h"))).unwrap_or(if t > 0.98 { 400.0 } else { 0.0 });
    let (all, _) = ui.allocate_exact_size(vec2(width, head + known * t), Sense::hover());
    let row = Rect::from_min_size(all.min, vec2(width, head));
    if ui.is_rect_visible(all) {
        let resp = ui.interact(row, id, Sense::click());
        widgets::note_control(&ctx, &r.title(), row, true);
        let hover = anim::toggle(&ctx, id.with("hover"), resp.hovered() || resp.has_focus(), Spring::SNAPPY);
        let p = ui.painter().clone();
        if hover > 0.01 {
            widgets::frame(&p, row.expand2(vec2(12.0, -2.0)), 16.0, theme::white(0.035 * hover));
        }
        if i > 0 {
            p.hline(row.left()..=row.right(), row.top(), egui::Stroke::new(1.0, theme::white(0.05 * (1.0 - hover))));
        }
        let mid = row.top() + (head - if under { 44.0 } else { 0.0 }) * 0.5;
        let tints = if wrong { [Tint::Failed, Tint::Plain] } else if r.on { [Tint::Accent, Tint::Plain] } else { [Tint::Off, Tint::Off] };
        draw::pair(&p, pos2(row.left(), mid), |_| false, from_glyph(&r.from), r.to.first().map_or(icons::PLUS, |t| to_glyph(&t.place)), tints);
        let at = pos2(row.left() + TEXT_X, mid - text_h * 0.5);
        let below = at + vec2(dot, title.size().y + 2.0);
        p.galley(at, title, inks);
        if dot > 0.0 {
            let glow = anim::toggle(&ctx, id.with("passes"), passes, Spring::SOFT);
            p.circle_filled(pos2(at.x + 4.0, below.y + 9.0), 4.0, theme::mix(theme::fg_4(), theme::accent(), glow));
        }
        p.galley(below, line, ink);
        if widgets::activated(&resp) {
            todo.push(Do::Open((!open).then_some(r.id)));
        }
        resp.on_hover_cursor(egui::CursorIcon::PointingHand);

        let menu = Rect::from_center_size(pos2(row.right() - 16.0, mid), vec2(32.0, 32.0));
        let mut su = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(pos2(menu.left() - 60.0, mid - 14.0), vec2(48.0, 28.0))));
        let mut on = r.on;
        if widgets::toggle(&mut su, ("route-on", r.id), &mut on) {
            todo.push(Do::Ask(Command::On { id: r.id, on }));
        }
        if let Some(b) = button {
            let at = if under { pos2(row.left() + TEXT_X, row.bottom() - 46.0) } else { pos2(menu.left() - 76.0 - button_w, mid - 18.0) };
            if widgets::activated_fresh(&b.show_at(ui, Rect::from_min_size(at, vec2(button_w, 36.0)))) {
                todo.push(match (free, &r.from) {
                    (Some(port), From::Port { others, only, .. }) => Do::Ask(Command::Save { route: Box::new(Route { from: From::Port { port, others: *others, only: *only }, ..r.clone() }), token: 0 }),
                    _ if r.circled => Do::Ask(Command::KeepOn(r.id)),
                    _ => Do::Ask(Command::Mute { id: r.id, muted: !r.muted }),
                });
            }
        }
        let items = [Item::new(tr("Edit")).icon(icons::PENCIL_SIMPLE), Item::new(tr("Duplicate")).icon(icons::COPY), Item::new(if r.muted { tr_ctx("osc route", "Unmute") } else { tr_ctx("osc route", "Mute") }).icon(if r.muted { icons::SPEAKER_HIGH } else { icons::SPEAKER_X }), Item::new(tr("Delete")).icon(icons::TRASH).danger()];
        match popup::menu_button(ui, ("route-menu", r.id), menu, icons::DOTS_THREE, tr("More"), &items) {
            Some(0) => todo.push(Do::Edit(Box::new(r.clone()), row, None)),
            // The copy waits, off, for what is to be different in it.
            Some(1) => todo.push(Do::Ask(Command::Save { route: Box::new(Route { id: 0, on: false, circled: false, ..r.clone() }), token: 0 })),
            Some(2) => todo.push(Do::Ask(Command::Mute { id: r.id, muted: !r.muted })),
            Some(_) => todo.push(Do::Delete(r.id, r.title())),
            None => {}
        }
    }
    if t <= 0.01 {
        return;
    }
    // What it opens into, cut at the row's end while that moves.
    let at = Rect::from_min_size(pos2(row.left(), row.bottom() - 8.0 * (1.0 - t.min(1.0))), vec2(width, 4_000.0));
    let mut bu = ui.new_child(UiBuilder::new().max_rect(at).id_salt((id, "body")));
    bu.set_clip_rect(Rect::from_min_max(row.left_bottom(), all.max).intersect(ui.clip_rect()));
    bu.multiply_opacity(((t - 0.3) / 0.6).clamp(0.0, 1.0));
    bu.spacing_mut().item_spacing = vec2(0.0, 0.0);
    if !open {
        bu.disable();
    }
    body(&mut bu, shown, live, todo);
    let measured = bu.min_rect().height();
    let h = anim::spring(&ctx, id.with("body-spring"), [measured], Spring::SNAPPY)[0];
    ctx.data_mut(|d| d.insert_temp(id.with("body-h"), h));
}

/// A route's blocks, joined, and what passes through it.
fn body(ui: &mut Ui, shown: &Shown, live: Option<&Live>, todo: &mut Vec<Do>) {
    let r = &shown.route;
    let width = ui.available_width();
    ui.add_space(4.0);
    let mut columns: Vec<Vec<(Block, &'static str, (String, String))>> = vec![vec![(Block::From, from_glyph(&r.from), from_says(r))]];
    if !r.change.none() {
        columns.push(vec![(Block::Change, icons::SLIDERS_HORIZONTAL, change_says(r))]);
    }
    columns.push(r.to.iter().enumerate().map(|(n, t)| (Block::To(n), to_glyph(&t.place), to_says(&t.place, &t.path))).collect());
    let runs = shown.state.runs();
    let joins = if runs { theme::alpha(theme::accent(), 0.7) } else { theme::white(0.16) };
    let (join, gap) = (28.0, 8.0);
    let beside = width >= 200.0 * columns.len() as f32 + join;
    let deep = columns.iter().map(Vec::len).max().unwrap_or(1) as f32;
    let count = columns.iter().map(Vec::len).sum::<usize>() as f32;
    let h = if beside { deep * (BLOCK_H + gap) - gap } else { count * (BLOCK_H + gap) - gap };
    let (area, _) = ui.allocate_exact_size(vec2(width, h), Sense::hover());
    // Beside one another each column has a like share; one whose words need more takes it from those with room to spare.
    let mut ws = vec![width; columns.len()];
    if beside {
        let share = (width - join * (columns.len() as f32 - 1.0)) / columns.len() as f32;
        let words = |text: &str, size: f32| ui.painter().layout_job(Txt::new(text, size).weight(weight::SEMIBOLD).job(f32::INFINITY)).size().x;
        let needs: Vec<f32> = columns.iter().map(|c| c.iter().map(|(_, _, (a, b))| words(a, 14.0).max(words(b, 12.5))).fold(0.0, f32::max) + draw::TILE + 44.0).collect();
        let (short, spare) = needs.iter().fold((0.0, 0.0), |(short, spare), n| (short + (n - share).max(0.0), spare + (share - n).max(0.0)));
        let moved = f32::min(short, spare);
        ws = needs.iter().map(|n| if *n > share { share + (n - share) * moved / short } else { share - (share - n) * if spare > 0.0 { moved / spare } else { 0.0 } }).collect();
    }
    let mut y = area.top();
    for (c, blocks) in columns.into_iter().enumerate() {
        let (w, left) = (ws[c], area.left() + ws[..c].iter().sum::<f32>() + join * c as f32);
        for (k, (block, glyph, says)) in blocks.into_iter().enumerate() {
            let at = if beside { pos2(left, area.top() + k as f32 * (BLOCK_H + gap)) } else { pos2(area.left(), y) };
            y += BLOCK_H + gap;
            let rect = Rect::from_min_size(at, vec2(w, BLOCK_H));
            let p = ui.painter();
            if beside && c > 0 {
                let mid = rect.center().y;
                p.rect_filled(Rect::from_min_max(pos2(rect.left() - join * if k == 0 { 1.0 } else { 0.5 }, mid - 1.0), pos2(rect.left(), mid + 1.0)), 0.0, joins);
                if k > 0 {
                    p.rect_filled(Rect::from_min_max(pos2(rect.left() - join * 0.5 - 1.0, mid - BLOCK_H - gap), pos2(rect.left() - join * 0.5 + 1.0, mid + 1.0)), 0.0, joins);
                }
            } else if !beside && c > 0 {
                let x = rect.left() + 14.0 + draw::TILE * 0.5;
                p.rect_filled(Rect::from_min_max(pos2(x - 1.0, rect.top() - gap), pos2(x + 1.0, rect.top())), 0.0, joins);
            }
            let resp = ui.interact(rect, ui.scope_id().with(("route-block", c, k)), Sense::click());
            widgets::note_control(ui.ctx(), &says.0, rect, true);
            let hover = anim::toggle(ui.ctx(), resp.id.with("hover"), resp.hovered() || resp.has_focus(), Spring::SNAPPY);
            let mut taking = orbiters_ui::shared::source(ui.painter(), resp.id, None, rect);
            let fill = theme::mix(theme::surface_soft(), theme::ink_700(), hover * 0.8);
            taking.ground(ui.painter(), orbiters_ui::shared::Ground { rect, radius: 18.0, fill, round: false }, |p| widgets::frame(p, rect, 18.0, fill));
            draw::block(ui.painter(), rect, glyph, &says.0, &says.1, if !r.on { Tint::Off } else if c == 0 { Tint::Accent } else { Tint::Plain });
            taking.done(ui.painter());
            if widgets::activated(&resp) {
                todo.push(Do::Edit(Box::new(r.clone()), rect, Some(block)));
            }
            resp.on_hover_cursor(egui::CursorIcon::PointingHand);
        }
    }
    let values: &[orbiters_n4n0_core::routes::engine::Value] = live.map_or(&[], |l| &l.values);
    if values.is_empty() {
        ui.add_space(18.0);
        return;
    }
    ui.add_space(12.0);
    for v in values.iter().take(VALUES) {
        let (line, _) = ui.allocate_exact_size(vec2(width, LINE_H), Sense::hover());
        value(ui, line, v);
    }
    let more = values.len().saturating_sub(VALUES) + live.map_or(0, |l| l.more);
    if more > 0 {
        let (line, _) = ui.allocate_exact_size(vec2(width, LINE_H), Sense::hover());
        widgets::text(ui.painter(), line.left_center(), Align2::LEFT_CENTER, &Txt::new(tr_n("and {count} more", "and {count} more", more as u64), 12.5).color(theme::fg_3()));
    }
    ui.add_space(14.0);
}

/// `FaceTracking/JawOpen   0.42 → 107   /face/jaw`.
fn value(ui: &Ui, line: Rect, v: &orbiters_n4n0_core::routes::engine::Value) {
    let p = ui.painter();
    let short = |a: &str| a.strip_prefix(orbiters_core::osc::PARAMETERS_PREFIX).unwrap_or(a).to_string();
    let y = line.center().y;
    let (from_w, mid) = (line.width() * 0.4, line.left() + line.width() * 0.5);
    let arrow = 9.0;
    widgets::text_truncated(p, pos2(line.left(), y), Align2::LEFT_CENTER, &Txt::new(short(&v.address), 13.0).color(theme::fg_2()), from_w - 8.0);
    let number = |s: &str| Txt::new(s.to_string(), 13.0).weight(weight::SEMIBOLD);
    let room = line.width() * 0.1 - arrow - 6.0;
    widgets::text_truncated(p, pos2(mid - arrow - 6.0, y), Align2::RIGHT_CENTER, &number(&v.came), room.max(40.0));
    widgets::icon(p, pos2(mid, y), icons::ARROW_RIGHT, 12.0, theme::fg_3());
    let (went, to) = if v.to.is_empty() { ("–", String::new()) } else { (v.went.as_str(), short(&v.to)) };
    widgets::text_truncated(p, pos2(mid + arrow + 6.0, y), Align2::LEFT_CENTER, &number(went), room.max(40.0));
    let x = line.left() + line.width() * 0.62;
    widgets::text_truncated(p, pos2(x, y), Align2::LEFT_CENTER, &Txt::new(to, 13.0).color(theme::fg_2()), line.right() - x);
}

/// Routes brought from OSCRouter, and what the last file gave.
fn bring(ui: &mut Ui, cx: &Cx, index: usize, tab: &Tab, todo: &mut Vec<Do>) {
    crate::pages::card_up_to(ui, cx, f32::INFINITY, index, |ui| {
        let width = ui.available_width();
        let b = Button::new(tr("Open a file")).icon(icons::FOLDER_OPEN).variant(Variant::Secondary).enabled(!tab.picking.running()).id_salt("route-file");
        let w = b.desired_width(ui);
        let text_w = (width - w - 16.0 - draw::TILE - 16.0).max(100.0);
        let title = ui.painter().layout_job(Txt::new(tr("Bring routes from OSCRouter"), 14.5).weight(weight::SEMIBOLD).line_height(20.0).job(text_w));
        let says = ui.painter().layout_job(Txt::new(tr("Open the file it saved; the routes arrive switched off."), 12.5).color(theme::fg_3()).line_height(18.0).job(text_w));
        let text_h = title.size().y + 2.0 + says.size().y;
        let (r, _) = ui.allocate_exact_size(vec2(width, text_h.max(40.0)), Sense::hover());
        let p = ui.painter();
        draw::tile(p, Rect::from_center_size(pos2(r.left() + draw::TILE * 0.5, r.center().y), vec2(draw::TILE, draw::TILE)), icons::LIST_CHECKS, Tint::Plain);
        let at = pos2(r.left() + draw::TILE + 16.0, r.center().y - text_h * 0.5);
        let below = at + vec2(0.0, title.size().y + 2.0);
        p.galley(at, title, theme::fg());
        p.galley(below, says, theme::fg_3());
        if widgets::activated_fresh(&b.show_at(ui, Rect::from_min_size(pos2(r.right() - w, r.center().y - 20.0), vec2(w, 40.0)))) {
            todo.push(Do::File);
        }
        let Some(brought) = &cx.snap.osc_routes.brought else { return };
        let mut lines: Vec<(&str, String, Color32)> = Vec::new();
        match &brought.problem {
            Some(problem) => lines.push((icons::WARNING_CIRCLE, problem.clone(), theme::WARN)),
            None if brought.added == 0 => lines.push((icons::WARNING_CIRCLE, tr("None of its routes can come here").into(), theme::WARN)),
            None => lines.push((icons::CHECK_CIRCLE, tr_n("{count} route arrived, switched off", "{count} routes arrived, switched off", brought.added as u64), theme::OK)),
        }
        if !brought.closed.is_empty() {
            let names = brought.closed.join(", ");
            lines.push((icons::DEVICE_MOBILE, orbiters_i18n::tr!("Heard other devices, and hears only this computer until you change it: {names}", names = names), theme::fg_2()));
        }
        lines.extend(brought.left.iter().take(8).map(|(name, why)| (icons::MINUS, orbiters_i18n::tr!("{name} stays behind: {why}", name = name, why = why.says()), theme::fg_3())));
        if brought.left.len() > 8 {
            lines.push((icons::MINUS, tr_n("and {count} more", "and {count} more", brought.left.len() as u64 - 8), theme::fg_3()));
        }
        ui.add_space(14.0);
        for (glyph, text, ink) in lines {
            let g = ui.painter().layout_job(Txt::new(text, 12.5).color(if ink == theme::OK { theme::fg_2() } else { ink }).line_height(18.0).job(width - 26.0));
            let (r, _) = ui.allocate_exact_size(vec2(width, g.size().y + 6.0), Sense::hover());
            widgets::icon(ui.painter(), pos2(r.left() + 8.0, r.top() + 9.0), glyph, 14.0, ink);
            ui.painter().galley(r.min + vec2(26.0, 0.0), g, ink);
        }
        let b = Button::new(tr("OK")).variant(Variant::Ghost).id_salt("route-file-seen");
        let w = b.desired_width(ui);
        let (r, _) = ui.allocate_exact_size(vec2(width, 36.0), Sense::hover());
        if widgets::activated_fresh(&b.show_at(ui, Rect::from_min_size(pos2(r.right() - w, r.top()), vec2(w, 36.0)))) {
            todo.push(Do::Ask(Command::BringSeen));
        }
    });
}
