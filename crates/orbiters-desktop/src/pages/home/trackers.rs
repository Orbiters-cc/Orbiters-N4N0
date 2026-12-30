//! VR settings' first card: the body trackers. Somebody without any sees one line and one button; the first time is one step after the
//! other in the same place; from then on each tracker, its battery, and "Reset". What it says is `crate::body_trackers`'s.

use super::*;
use crate::body_trackers::{self as shown, Ask, Getting, Item, Problem, Reset, Server, Setup, Status, PLACES};
use crate::vr_space::Inks;
use orbiters_trackers::{Part, State};
use orbiters_ui::popup;

const ROW: f32 = 46.0;

/// What a person of no known height is shown first.
const USUAL: u16 = 170;

pub(super) fn card(ui: &mut Ui, cx: &Cx, inks: Inks) {
    if !shown::offered(cx.snap) {
        return;
    }
    let s: &Status = &cx.snap.trackers;
    if s.added {
        // The service hears that the page is there: the server runs that long.
        let id = Id::unique("home-trackers-looked");
        let now = anim::time(ui.ctx());
        if ui.data(|d| d.get_temp::<f64>(id)).is_none_or(|last| now - last >= shown::LOOK_EVERY || now < last) {
            ui.data_mut(|d| d.insert_temp(id, now));
            cx.ctl.trackers(Ask::Look);
        }
        super::super::frame_in(ui.ctx(), shown::LOOK_EVERY);
    }
    let (columns, w) = orbiters_ui::layout::section_columns(ui.available_width(), 24.0);
    let wide = columns as f32 * (w + 24.0) - 24.0;
    section_up_to(ui, cx, wide, 1, icons::PERSON_ARMS_SPREAD, tr(shown::TITLE), Some(tr("Your hips and legs move in VRChat as you do")), |ui| {
        ui.add_space(8.0);
        if !s.added {
            add(ui, cx, s);
        } else {
            if let Some(problem) = s.problem {
                trouble(ui, cx, problem);
            }
            match (s.getting, s.setup) {
                (Some(how), _) => getting(ui, how),
                (None, Some(step)) => first_time(ui, cx, s, step, inks),
                // Nothing could be got yet: what is wrong says all.
                (None, None) if s.list.is_empty() && matches!(s.problem, Some(Problem::NoDownload | Problem::NoStart)) => stop(ui, cx),
                (None, None) => daily(ui, cx, s, inks),
            }
        }
        ui.add_space(8.0);
    });
    ui.add_space(24.0);
}

/// Text over the whole width, or `width` of it; its height.
fn para(ui: &mut Ui, words: &str, size: f32, color: egui::Color32) {
    let galley = ui.painter().layout_job(Txt::new(words, size).color(color).line_height((size * 1.5).round()).job(ui.available_width()));
    let (at, _) = ui.allocate_exact_size(vec2(ui.available_width(), galley.size().y), Sense::hover());
    ui.painter().galley(at.min, galley, color);
}

/// What Home's tile and All tools' say of this page where there is no SteamVR: it is about trackers alone there.
pub(super) fn tile_note(snap: &crate::state::Snapshot) -> Option<String> {
    (!orbiters_core::here::HERE.driver).then(|| match snap.trackers.on() {
        0 => tr(shown::TITLE).to_string(),
        n => orbiters_i18n::tr_n("{count} tracker is on.", "{count} trackers are on.", n as u64),
    })
}

struct Press<'a> {
    ask: Ask,
    glyph: &'a str,
    label: &'a str,
    variant: Variant,
}

impl<'a> Press<'a> {
    fn new(ask: Ask, glyph: &'a str, label: &'a str) -> Self {
        Self { ask, glyph, label, variant: Variant::Secondary }
    }
    fn main(self) -> Self {
        Self { variant: Variant::Primary, ..self }
    }
    fn button(&self) -> Button<'a> {
        Button::new(self.label).icon(self.glyph).variant(self.variant).id_salt(("home-trackers", self.label))
    }
}

/// How high the presses are in `width`, on as many rows as their words need; drawn from `at` where that is given.
fn presses(ui: &mut Ui, cx: &Cx, width: f32, all: &[Press], at: Option<Pos2>) -> f32 {
    let (mut x, mut y) = (0.0, 0.0);
    for press in all {
        let button = press.button();
        let w = button.desired_width(ui).min(width);
        if x > 0.0 && x + w > width {
            (x, y) = (0.0, y + 48.0);
        }
        if let Some(at) = at {
            if button.show_at(ui, Rect::from_min_size(at + vec2(x, y), vec2(w, 40.0))).clicked() {
                cx.ctl.trackers(press.ask.clone());
            }
        }
        x += w + 8.0;
    }
    if all.is_empty() { 0.0 } else { y + 40.0 }
}

fn row_of(ui: &mut Ui, cx: &Cx, all: &[Press]) {
    let width = ui.available_width();
    let height = presses(ui, cx, width, all, None);
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    presses(ui, cx, width, all, Some(rect.min));
}

fn add(ui: &mut Ui, cx: &Cx, s: &Status) {
    para(ui, tr("Wear SlimeVR trackers and N4N0 brings them into VRChat. It talks to them itself, so you need no other app while you play."), 14.0, theme::fg_2());
    if s.elsewhere {
        ui.add_space(6.0);
        para(ui, tr("N4N0 knows your trackers already, and where you wear each one."), 13.0, theme::fg_3());
    }
    ui.add_space(16.0);
    row_of(ui, cx, &[Press::new(Ask::Add, icons::PLUS, tr("Add SlimeVR trackers")).main()]);
    ui.add_space(10.0);
    para(ui, tr("New trackers join your Wi-Fi with SlimeVR's own app, once."), 12.5, theme::fg_3());
}

fn trouble(ui: &mut Ui, cx: &Cx, problem: Problem) {
    let press = match problem {
        Problem::LocalNetwork => Some((None, icons::GEAR_SIX, tr("Open Settings"))),
        Problem::NoDownload | Problem::NoStart => Some((Some(Ask::TryAgain), icons::ARROW_CLOCKWISE, tr("Try again"))),
        Problem::NobodyAnswers | Problem::SlimeVrOpen | Problem::NotInGame => None,
    };
    let made = press.as_ref().map(|(_, glyph, label)| Button::new(label).icon(glyph).variant(Variant::Secondary).size(widgets::Size::Sm).id_salt("home-trackers-trouble"));
    let width = ui.available_width();
    let wide = made.as_ref().map_or(0.0, |b| b.desired_width(ui));
    let under = wide > 0.0 && width - wide < 360.0;
    let room = width - 62.0 - if under || wide == 0.0 { 0.0 } else { wide + 16.0 };
    let words = ui.painter().layout_job(Txt::new(problem.words(), 13.0).color(theme::fg()).line_height(19.0).job(room));
    let height = words.size().y + 28.0 + if under { 40.0 } else { 0.0 };
    let (rect, _) = ui.allocate_exact_size(vec2(width, height.max(52.0)), Sense::hover());
    widgets::frame(ui.painter(), rect, 16.0, theme::control());
    let middle = if under { rect.top() + 14.0 + words.size().y * 0.5 } else { rect.center().y };
    widgets::icon(ui.painter(), pos2(rect.left() + 24.0, middle), icons::WARNING_CIRCLE, 18.0, theme::WARN);
    ui.painter().galley(pos2(rect.left() + 46.0, middle - words.size().y * 0.5), words, theme::fg());
    if let (Some(button), Some((ask, ..))) = (made, press) {
        let at = if under { pos2(rect.left() + 46.0, rect.bottom() - 44.0) } else { pos2(rect.right() - 16.0 - wide, rect.center().y - 16.0) };
        if button.show_at(ui, Rect::from_min_size(at, vec2(wide, 32.0))).clicked() {
            match ask {
                Some(ask) => cx.ctl.trackers(ask),
                None => {
                    #[cfg(target_os = "macos")]
                    drop(super::super::network::open_local_network());
                }
            }
        }
    }
    ui.add_space(16.0);
}

fn getting(ui: &mut Ui, how: Getting) {
    let (words, share) = match how {
        Getting::Downloading { percent, megabytes } => (tr!("Downloading what your trackers need: {percent} % of {size} MB", percent = percent, size = megabytes), f32::from(percent) / 100.0),
        Getting::Checking => (tr("Almost ready").to_string(), 1.0),
    };
    para(ui, &words, 14.0, theme::fg_2());
    ui.add_space(12.0);
    // (`widgets::progress` is a disk's: it warns as it fills.)
    let share = anim::spring_from(ui.ctx(), Id::unique("home-trackers-getting"), [0.0], [share], Spring::SOFT)[0].clamp(0.0, 1.0);
    let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 6.0), Sense::hover());
    if orbiters_ui::retro::on() {
        orbiters_ui::retro::level(ui.painter(), bar, share, theme::accent());
    } else if orbiters_ui::cells::on() {
        orbiters_ui::cells::level(ui.painter(), bar, share, theme::accent());
    } else {
        ui.painter().rect_filled(bar, theme::radius(3.0), theme::white(0.07));
        ui.painter().rect_filled(Rect::from_min_size(bar.min, vec2((bar.width() * share).max(6.0), 6.0)), theme::radius(3.0), theme::accent());
    }
    ui.add_space(12.0);
}

/// A picture beside words and presses, or over them where the page is narrow.
fn step(ui: &mut Ui, cx: &Cx, title: &str, line: &str, all: &[Press], more: Option<(f32, &mut dyn FnMut(&mut Ui, Rect))>, art: impl FnOnce(&egui::Painter, Rect)) {
    let width = ui.available_width();
    let beside = width >= 520.0;
    let picture = if beside { vec2(190.0, 250.0) } else { vec2(width, 200.0) };
    let text_w = if beside { width - picture.x - 32.0 } else { width };
    let title = ui.painter().layout_job(Txt::new(title, 22.0).weight(weight::SEMIBOLD).line_height(28.0).job(text_w));
    let line = ui.painter().layout_job(Txt::new(line, 14.0).color(theme::fg_2()).line_height(21.0).job(text_w));
    let more_h = more.as_ref().map_or(0.0, |(h, _)| h + 16.0);
    let buttons_h = presses(ui, cx, text_w, all, None);
    let text_h = title.size().y + 8.0 + line.size().y + more_h + if buttons_h > 0.0 { 20.0 + buttons_h } else { 0.0 };
    let height = if beside { picture.y.max(text_h) } else { picture.y + 16.0 + text_h };
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let at = Rect::from_min_size(rect.min, picture);
    art(ui.painter(), at);
    let left = if beside { at.right() + 32.0 } else { rect.left() };
    let mut y = if beside { rect.center().y - text_h * 0.5 } else { at.bottom() + 16.0 };
    let (title_h, line_h) = (title.size().y, line.size().y);
    ui.painter().galley(pos2(left, y), title, theme::fg());
    y += title_h + 8.0;
    ui.painter().galley(pos2(left, y), line, theme::fg_2());
    y += line_h;
    if let Some((h, draw)) = more {
        draw(ui, Rect::from_min_size(pos2(left, y + 16.0), vec2(text_w, h)));
        y += h + 16.0;
    }
    presses(ui, cx, text_w, all, Some(pos2(left, y + 20.0)));
}

fn first_time(ui: &mut Ui, cx: &Cx, s: &Status, now: Setup, inks: Inks) {
    let leave = Press::new(Ask::Leave, icons::X, tr("Cancel"));
    let placed: Vec<Part> = s.list.iter().filter(|i| i.is_on()).filter_map(|i| i.part).collect();
    let dots = |ask: Option<Part>| {
        let mut dots: Vec<(Part, Dot)> = placed.iter().filter(|p| Some(**p) != ask).map(|p| (*p, Dot::Good)).collect();
        dots.extend(ask.map(|p| (p, Dot::Asked)));
        dots
    };
    match now {
        Setup::Find { found } => {
            let title = if found == 0 { tr("Turn your trackers on").to_string() } else { orbiters_i18n::tr_n("{count} tracker found", "{count} trackers found", found.into()) };
            let line = if s.server == Server::On && found > 0 { tr("N4N0 waits a moment for more.") } else { tr("N4N0 looks for them. This takes a few seconds.") };
            let t = anim::clock(ui.ctx(), 30.0);
            step(ui, cx, &title, line, &[leave], None, |p, r| {
                figure(p, r, inks, Pose::Stands, &[]);
                calls(p, r, inks, t);
            });
        }
        Setup::Tap { part, placed, found } => {
            let line = tr!("{done} of {all} are in place. N4N0 feels the tap.", done = placed, all = found);
            let t = anim::clock(ui.ctx(), 60.0);
            step(ui, cx, shown::tap_words(part), &line, &[Press::new(Ask::Skip, icons::ARROW_RIGHT, tr("I wear none there")), leave], None, |p, r| {
                figure(p, r, inks, Pose::Stands, &dots(Some(part)));
                pulse(p, r, inks, part, t);
            });
        }
        Setup::Height => {
            let id = Id::unique("home-trackers-height");
            let mut cm = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or_else(|| f32::from(s.height_cm.unwrap_or(USUAL)));
            let next = Press::new(Ask::Height(cm.round() as u16), icons::CHECK, tr("That's me")).main();
            step(ui, cx, tr("How tall are you?"), tr("Without shoes. Your legs in VRChat are as long as yours."), &[next, leave], Some((32.0, &mut |ui, at| height_slider(ui, at, &mut cm))), |p, r| {
                figure(p, r, inks, Pose::Stands, &dots(None));
                measure(p, r, inks);
            });
            ui.data_mut(|d| d.insert_temp(id, cm));
        }
        Setup::Stand { again } => {
            let counting = matches!(s.reset, Some(Reset::Counting(_)));
            let line = match again && !counting {
                true => tr("That didn't work. Check that all your trackers are on, then try once more."),
                false => tr("Feet as wide as your hips, arms at your sides. You have five seconds to get there."),
            };
            let ready = Press::new(Ask::Ready, icons::PLAY, tr("I'm ready")).main();
            let all = if counting { vec![leave] } else { vec![ready, leave] };
            step(ui, cx, tr("Stand straight and look ahead"), line, &all, None, |p, r| {
                figure(p, r, inks, Pose::Stands, &dots(None));
                count(p, r, inks, s.reset);
            });
        }
        Setup::Lean => step(ui, cx, tr("Bend forward a little, like a skier"), tr("Knees bent, back straight. N4N0 sees how each tracker sits on you."), &[leave], None, |p, r| {
            figure(p, r, inks, Pose::Leans, &dots(None));
            count(p, r, inks, s.reset);
        }),
        Setup::Done => step(ui, cx, tr("Your trackers are ready"), tr("In VRChat, choose Calibrate FBT and pull both triggers."), &[Press::new(Ask::Leave, icons::CHECK, tr("Done")).main()], None, |p, r| figure(p, r, inks, Pose::Stands, &dots(None))),
    }
}

fn height_slider(ui: &mut Ui, at: Rect, cm: &mut f32) {
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(at).layout(egui::Layout::left_to_right(egui::Align::Center)));
    let (low, high) = (f32::from(*shown::HEIGHTS.start()), f32::from(*shown::HEIGHTS.end()));
    widgets::slider_for(&mut child, "home-trackers-height-slider", cm, low..=high, 1.0, 120.0, |v| shown::height_words(v.round() as u16));
}

fn daily(ui: &mut Ui, cx: &Cx, s: &Status, inks: Inks) {
    let width = ui.available_width();
    let beside = width >= 560.0;
    // (What is wrong is said over it, and an empty list says so itself.)
    if s.on() > 0 || (s.problem.is_none() && !s.list.is_empty()) {
        para(ui, &s.line(), 14.0, theme::fg_2());
        ui.add_space(12.0);
    }
    if s.calling > 0 {
        let words = orbiters_i18n::tr_n("{count} new tracker is calling. Is it yours?", "{count} new trackers are calling. Are they yours?", s.calling.into());
        para(ui, &words, 14.0, theme::fg());
        ui.add_space(10.0);
        row_of(ui, cx, &[Press::new(Ask::Theirs(true), icons::CHECK, tr("Yes, add")).main(), Press::new(Ask::Theirs(false), icons::X, tr("Not mine"))]);
        ui.add_space(16.0);
    }
    let rows = s.list.len().max(1) as f32 * ROW;
    let picture = if beside { 190.0 } else { 0.0 };
    let (rect, _) = ui.allocate_exact_size(vec2(width, if beside { rows.max(250.0) } else { rows }), Sense::hover());
    if beside {
        let dots: Vec<_> = s.list.iter().filter_map(|i| Some((i.part?, dot_of(i)))).collect();
        let at = Rect::from_min_size(pos2(rect.left(), rect.center().y - 125.0), vec2(picture, 250.0));
        figure(ui.painter(), at, inks, Pose::Stands, &dots);
        count(ui.painter(), at, inks, s.reset);
    }
    let left = rect.left() + if beside { picture + 32.0 } else { 0.0 };
    let mut at = Rect::from_min_size(pos2(left, if beside { rect.center().y - rows * 0.5 } else { rect.top() }), vec2(rect.right() - left, ROW));
    if s.list.is_empty() {
        widgets::text_truncated(ui.painter(), at.left_center(), Align2::LEFT_CENTER, &Txt::new(tr("No trackers yet. Turn yours on."), 13.5).color(theme::fg_3()), at.width());
    }
    for (n, item) in s.list.iter().enumerate() {
        if n > 0 {
            ui.painter().hline(at.x_range(), at.top(), theme::hairline());
        }
        tracker(ui, cx, at, item);
        at = at.translate(vec2(0.0, ROW));
    }
    ui.add_space(16.0);
    let counting = matches!(s.reset, Some(Reset::Counting(_)));
    let reset = match counting {
        true => Press::new(Ask::StopReset, icons::X, tr("Cancel")),
        false => Press::new(Ask::Reset, icons::ARROW_COUNTER_CLOCKWISE, tr("Reset trackers")).main(),
    };
    let on = s.server == Server::On && s.on() > 0;
    let mut all = if on { vec![reset] } else { Vec::new() };
    all.push(Press::new(Ask::SetUp, icons::PERSON_ARMS_SPREAD, tr("Set up again")));
    row_of(ui, cx, &all);
    ui.add_space(10.0);
    let hint = match s.reset {
        Some(Reset::Counting(n)) => tr!("Stand straight and look ahead: {seconds}", seconds = n),
        Some(Reset::Done) => tr("Done").to_string(),
        Some(Reset::Failed) => tr("The reset didn't work. Try it once more.").to_string(),
        None if on => tr("When a leg looks turned, reset: stand straight and look ahead for three seconds.").to_string(),
        None => String::new(),
    };
    if !hint.is_empty() {
        para(ui, &hint, 12.5, if s.reset.is_some() { theme::fg() } else { theme::fg_3() });
        ui.add_space(12.0);
    }
    widgets::separator(ui);
    let known = s.height_cm.unwrap_or(USUAL);
    let id = Id::unique("home-trackers-height-now");
    widgets::field(ui, tr("Your height"), Some(tr("Without shoes. Your legs in VRChat are as long as yours.")), widgets::SLIDER_BAR + 120.0, |ui| {
        // Told once it rests: the server makes the whole body anew each time.
        let (mut cm, since) = ui.data(|d| d.get_temp::<(f32, f64)>(id)).unwrap_or((f32::from(known), 0.0));
        let now = anim::time(ui.ctx());
        let (low, high) = (f32::from(*shown::HEIGHTS.start()), f32::from(*shown::HEIGHTS.end()));
        if widgets::slider_for(ui, "home-trackers-height-now-slider", &mut cm, low..=high, 1.0, 120.0, |v| shown::height_words(v.round() as u16)) {
            ui.data_mut(|d| d.insert_temp(id, (cm, now)));
            super::super::frame_in(ui.ctx(), 0.6);
        } else if since > 0.0 && now - since > 0.5 {
            ui.data_mut(|d| d.remove::<(f32, f64)>(id));
            cx.ctl.trackers(Ask::Height(cm.round() as u16));
        }
    });
    widgets::separator(ui);
    stop(ui, cx);
}

fn stop(ui: &mut Ui, cx: &Cx) {
    let label = tr("Stop using them");
    let button = Button::new(label).variant(Variant::Ghost).size(widgets::Size::Sm).id_salt("home-trackers-off");
    let wide = button.desired_width(ui);
    widgets::field(ui, tr("Trackers on this computer"), Some(tr("N4N0 keeps where you wear each one.")), wide, |ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(wide, 32.0), Sense::hover());
        if button.show_at(ui, rect).clicked() {
            cx.ctl.trackers(Ask::Off);
        }
    });
}

fn tracker(ui: &mut Ui, cx: &Cx, at: Rect, item: &Item) {
    let title = item.title();
    let quiet = !item.is_on();
    let menu = Rect::from_center_size(pos2(at.right() - 16.0, at.center().y), vec2(32.0, 32.0));
    let percent = item.percent().filter(|_| !quiet).map(|p| format!("{p} %"));
    let p = ui.painter();
    if let Some(percent) = &percent {
        let ink = if item.is_low() { theme::WARN } else { theme::fg_2() };
        widgets::text_truncated(p, pos2(menu.left() - 8.0, at.center().y), Align2::RIGHT_CENTER, &Txt::new(percent, 13.5).color(ink), 60.0);
    }
    let room = menu.left() - 8.0 - 56.0 - at.left();
    let note = item.note();
    let share = if note.is_some() { 0.5 } else { 1.0 };
    let name = widgets::text_truncated(p, at.left_center(), Align2::LEFT_CENTER, &Txt::new(&title, 14.0).weight(weight::MEDIUM).color(if quiet { theme::fg_3() } else { theme::fg() }), room * share);
    if let Some((words, act)) = note {
        let from = name.right() + 14.0;
        let ink = if act { theme::WARN } else { theme::fg_3() };
        widgets::text_truncated(p, pos2(from, at.center().y), Align2::LEFT_CENTER, &Txt::new(words, 12.5).color(ink), at.left() + room - from);
    }
    let mut items: Vec<popup::Item> = PLACES.iter().map(|p| { let i = popup::Item::new(shown::part_name(*p)); if Some(*p) == item.part { i.icon(icons::CHECK) } else { i } }).collect();
    items.push(popup::Item::new(tr("Not worn")));
    items.push(popup::Item::new(tr("Remove")).icon(icons::TRASH).danger());
    if let Some(i) = popup::menu_button(ui, ("home-trackers-row", item.id), menu, icons::DOTS_THREE, &title, &items) {
        cx.ctl.trackers(match PLACES.get(i) {
            Some(part) => Ask::Place { id: item.id, part: Some(*part) },
            None if i == PLACES.len() => Ask::Place { id: item.id, part: None },
            None => Ask::Remove { id: item.id },
        });
    }
}

fn dot_of(item: &Item) -> Dot {
    match item.state {
        Some(State::Good | State::NotPlaced) if !item.is_low() => Dot::Good,
        None | Some(State::Off) => Dot::Off,
        Some(_) => Dot::Warn,
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Dot {
    Good,
    Warn,
    Off,
    Asked,
}

#[derive(Clone, Copy, PartialEq)]
enum Pose {
    Stands,
    Leans,
}

/// The joints of a figure of height 1, as in a mirror: its left is on the left.
struct Body {
    head: Vec2,
    neck: Vec2,
    chest: Vec2,
    hip: Vec2,
    /// Shoulder, elbow, hand; hip, knee, ankle, toes.
    arms: [[Vec2; 3]; 2],
    legs: [[Vec2; 4]; 2],
}

impl Body {
    fn of(pose: Pose) -> Self {
        let v = |x: f32, y: f32| vec2(x, y);
        match pose {
            Pose::Stands => {
                let arm = |s: f32| [v(s * 0.115, 0.205), v(s * 0.165, 0.355), v(s * 0.185, 0.49)];
                let leg = |s: f32| [v(s * 0.055, 0.50), v(s * 0.072, 0.72), v(s * 0.082, 0.93), v(s * 0.115, 0.955)];
                Self { head: v(0.0, 0.075), neck: v(0.0, 0.165), chest: v(0.0, 0.28), hip: v(0.0, 0.47), arms: [arm(-1.0), arm(1.0)], legs: [leg(-1.0), leg(1.0)] }
            }
            // From the side, looking to the right.
            Pose::Leans => {
                let arm = |d: f32| [v(0.075 + d, 0.335), v(0.03 + d, 0.47), v(0.13 + d, 0.55)];
                let leg = |d: f32| [v(-0.09 + d, 0.565), v(0.06 + d, 0.725), v(-0.03 + d, 0.93), v(0.05 + d, 0.955)];
                Self { head: v(0.18, 0.205), neck: v(0.105, 0.285), chest: v(0.05, 0.375), hip: v(-0.09, 0.545), arms: [arm(0.0), arm(0.03)], legs: [leg(0.0), leg(0.05)] }
            }
        }
    }

    /// Where a tracker sits.
    fn at(&self, part: Part) -> Vec2 {
        use Part::*;
        let on = |a: Vec2, b: Vec2, t: f32| a + (b - a) * t;
        let limb = |left: bool| usize::from(!left);
        match part {
            Head => self.head,
            Neck => self.neck,
            UpperChest | LowerChest => self.chest,
            LeftShoulder | LeftUpperArm | LeftElbow | RightShoulder | RightUpperArm | RightElbow => {
                let arm = &self.arms[limb(matches!(part, LeftShoulder | LeftUpperArm | LeftElbow))];
                on(arm[0], arm[1], 0.6)
            }
            LeftLowerArm | LeftWrist | LeftHand => self.arms[0][2],
            RightLowerArm | RightWrist | RightHand => self.arms[1][2],
            LeftUpperLeg | LeftKnee => on(self.legs[0][0], self.legs[0][1], 0.65),
            RightUpperLeg | RightKnee => on(self.legs[1][0], self.legs[1][1], 0.65),
            LeftLowerLeg | LeftAnkle => on(self.legs[0][1], self.legs[0][2], 0.7),
            RightLowerLeg | RightAnkle => on(self.legs[1][1], self.legs[1][2], 0.7),
            LeftFoot => self.legs[0][3],
            RightFoot => self.legs[1][3],
            _ => self.hip,
        }
    }
}

fn placed_in(r: Rect) -> (Pos2, f32) {
    (pos2(r.center().x, r.top()), r.height())
}

/// All within `r` of the line from `a` to `z`, as an outline: the look makes a pane of its own of each large disc (`orbiters_ui::surface`).
fn capsule(p: &egui::Painter, a: Pos2, z: Pos2, r: f32, color: egui::Color32) {
    const HALF: usize = 14;
    let along = (z - a).angle();
    let point = |n: usize| {
        let turn = along - std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * (n % (HALF + 1)) as f32 / HALF as f32;
        let (end, turn) = if n <= HALF { (z, turn) } else { (a, turn + std::f32::consts::PI) };
        end + Vec2::angled(turn) * r
    };
    p.add(egui::Shape::convex_polygon((0..2 * (HALF + 1)).map(point).collect(), color, egui::Stroke::NONE));
}

fn figure(p: &egui::Painter, r: Rect, inks: Inks, pose: Pose, dots: &[(Part, Dot)]) {
    let (from, h) = placed_in(r);
    let b = Body::of(pose);
    let to = |v: Vec2| from + v * h;
    // (Its parts lie over each other: one full colour, or the joints would show.)
    let skin = theme::mix(inks.ground.to_opaque(), inks.ink, 0.2);
    let line = |a: Vec2, z: Vec2, w: f32| capsule(p, to(a), to(z), w * h * 0.5, skin);
    for arm in &b.arms {
        line(arm[0], arm[1], 0.05);
        line(arm[1], arm[2], 0.044);
        line(b.neck + (arm[0] - b.neck) * 0.3, arm[0], 0.05);
    }
    for leg in &b.legs {
        line(leg[0], leg[1], 0.078);
        line(leg[1], leg[2], 0.058);
        line(leg[2], leg[3], 0.042);
    }
    line(b.neck + (b.chest - b.neck) * 0.55, b.chest, 0.17);
    line(b.chest, b.hip, 0.15);
    line(b.head, b.neck, 0.05);
    capsule(p, to(b.head), to(b.head), 0.068 * h, skin);
    for (part, dot) in dots {
        let c = to(b.at(*part));
        let size = 0.021 * h;
        capsule(p, c, c, size + 2.0, inks.ground.to_opaque());
        match dot {
            Dot::Good => drop(p.circle_filled(c, size, inks.accent)),
            Dot::Warn => drop(p.circle_filled(c, size, inks.warn)),
            Dot::Off => drop(p.circle_stroke(c, size - 1.0, egui::Stroke::new(1.6, inks.quiet))),
            Dot::Asked => drop(p.circle_filled(c, size, inks.ink)),
        }
    }
}

/// Rings go out from where the tap is wanted.
fn pulse(p: &egui::Painter, r: Rect, inks: Inks, part: Part, t: f64) {
    let (from, h) = placed_in(r);
    let c = from + Body::of(Pose::Stands).at(part) * h;
    for n in 0..2 {
        let share = ((t * 0.8 + f64::from(n) * 0.5) % 1.0) as f32;
        p.circle_stroke(c, h * (0.03 + 0.07 * share), egui::Stroke::new(2.0, inks.accent.gamma_multiply(1.0 - share)));
    }
}

/// Somebody looks for the trackers: each place lights up in turn.
fn calls(p: &egui::Painter, r: Rect, inks: Inks, t: f64) {
    let (from, h) = placed_in(r);
    let b = Body::of(Pose::Stands);
    for (n, part) in PLACES.into_iter().enumerate() {
        let share = ((t * 0.7 - n as f64 * 0.11).rem_euclid(1.6)).min(1.0) as f32;
        let c = from + b.at(part) * h;
        p.circle_filled(c, 0.017 * h, inks.accent.gamma_multiply(0.15 + 0.75 * (share * std::f32::consts::PI).sin().max(0.0)));
    }
}

/// A line beside the figure from its soles to the top of its head.
fn measure(p: &egui::Painter, r: Rect, inks: Inks) {
    let (from, h) = placed_in(r);
    let x = from.x + 0.29 * h;
    let stroke = egui::Stroke::new(2.0, inks.accent);
    let (top, bottom) = (from.y + 0.007 * h, from.y + 0.976 * h);
    p.line_segment([pos2(x, top), pos2(x, bottom)], stroke);
    for y in [top, bottom] {
        p.line_segment([pos2(x - 6.0, y), pos2(x + 6.0, y)], stroke);
    }
}

/// The seconds that are left, large, beside the head.
fn count(p: &egui::Painter, r: Rect, inks: Inks, reset: Option<Reset>) {
    let (from, h) = placed_in(r);
    let c = from + vec2(-0.27 * h, 0.12 * h);
    match reset {
        Some(Reset::Counting(n)) => {
            widgets::text(p, c, Align2::CENTER_CENTER, &Txt::new(n.max(1).to_string(), 40.0).weight(weight::SEMIBOLD).color(inks.accent));
        }
        Some(Reset::Done) => widgets::icon(p, c, icons::CHECK_CIRCLE, 32.0, inks.accent),
        Some(Reset::Failed) => widgets::icon(p, c, icons::WARNING_CIRCLE, 32.0, inks.warn),
        None => {}
    }
}
