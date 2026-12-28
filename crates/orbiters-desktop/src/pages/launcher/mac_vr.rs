//! Play in VR on a Mac (`orbiters_core::mac_vr`): a press first asks what there is (`vr status`); with everything there it plays, else one dialog leads
//! through what lacks, a step at a time, each read again from the engine while it is open. Under the Play buttons, where the headset is while VRChat runs in it.

use super::super::auto_accept::para;
use super::super::block;
use super::{destinations, Cx, State};
use egui::{pos2, vec2, Align2, Id, Rect, Sense, Ui};
use orbiters_core::launcher::{Action, Game, LaunchMode};
use orbiters_core::locks::*;
use orbiters_core::mac_vr::{Headset, MacVr, Need, Stage, VrJob, VrRun, VrStatus, TOOLS_TERMS};
use orbiters_i18n::{mark, tr};
use orbiters_ui::anim;
use orbiters_ui::dialog::{self, Dialog, Part};
use orbiters_ui::icons;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, Variant};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How often the open dialog asks again, and how long a press waits for its answer.
const AGAIN: Duration = Duration::from_secs(2);
const ANSWER_WITHIN: Duration = Duration::from_secs(12);

/// What a press of Play in VR goes on with once everything is there.
#[derive(Clone, Debug)]
pub(super) enum Go {
    /// Home's Play on this profile, into the place Where has chosen.
    Home(u32),
    /// An invite's own button.
    Do(Action),
}

struct Setup {
    go: Go,
    from: Rect,
    serial: u64,
    /// The answer waited for is one after this many.
    looks: u64,
    since: Instant,
    /// The dialog is out; before that the press waits for its answer.
    open: bool,
    asked: Instant,
    /// "It is plugged in": the next thing to look at is Developer Mode, which nothing outside the headset can tell.
    plugged: bool,
    /// A picture's: nothing is asked.
    still: bool,
}

static SETUP: Mutex<Option<Setup>> = Mutex::new(None);
/// Refused starts seen ([`MacVr::refused`]); none before the first look.
static REFUSED: Mutex<Option<u64>> = Mutex::new(None);

/// Play in VR, pressed on the button at `from`.
pub(super) fn press(state: &mut State, cx: &Cx, clock: f64, go: Go, from: Rect) {
    let mut setup = SETUP.locked();
    let serial = setup.as_ref().map_or(1, |s| s.serial + 1);
    let now = Instant::now();
    *setup = Some(Setup { go, from, serial, looks: state.data.vr.looks, since: now, open: false, asked: now, plugged: false, still: false });
    drop(setup);
    state.act(cx, clock, Action::LookVr);
}

/// A press waits for what the engine says: its button turns meanwhile.
pub(super) fn asking() -> bool {
    SETUP.locked().as_ref().is_some_and(|s| !s.open)
}

/// A picture's dialog.
pub fn stage(plugged: bool) {
    let now = Instant::now();
    *SETUP.locked() = Some(Setup { go: Go::Home(0), from: Rect::from_min_size(pos2(300.0, 160.0), vec2(300.0, 84.0)), serial: 1, looks: 0, since: now, open: true, asked: now, plugged, still: true });
}

pub fn unstage() {
    *SETUP.locked() = None;
}

/// The press decided, a refused start taken in, and the dialog: once a frame, by Home's Play part.
pub(super) fn turn(ui: &mut Ui, cx: &mut Cx, state: &mut State) {
    let vr = state.data.vr.clone();
    let clock = anim::time(ui.ctx());
    let mut guard = SETUP.locked();
    {
        // A start the program refused because something lacks (from here or elsewhere): what it is shows.
        let mut seen = REFUSED.locked();
        let new = seen.replace(vr.refused).is_some_and(|before| vr.refused > before);
        if new && guard.as_ref().is_none_or(|s| !s.open) {
            let now = Instant::now();
            let serial = guard.as_ref().map_or(1, |s| s.serial + 1);
            let go = Go::Home(super::states::next_here(&super::states::profiles(&state.data, state.added_profile), state.chosen_profile));
            *guard = Some(Setup { go, from: Rect::from_min_size(ui.cursor().min, vec2(200.0, 84.0)), serial, looks: vr.looks, since: now, open: true, asked: now - AGAIN, plugged: false, still: false });
        }
    }
    let Some(setup) = guard.as_mut() else { return };
    if !setup.open {
        ui.ctx().request_repaint_after(Duration::from_millis(200));
        let answered = vr.looks > setup.looks;
        if !answered && setup.since.elapsed() < ANSWER_WITHIN {
            return;
        }
        let ready = answered && vr.look_failed.is_none() && vr.status.as_ref().is_some_and(|s| s.lacks().is_none());
        if ready {
            let go = setup.go.clone();
            *guard = None;
            drop(guard);
            return start(state, cx, clock, go);
        }
        setup.open = true;
        setup.asked = Instant::now();
    }
    if !setup.still && vr.job.is_none() && setup.asked.elapsed() >= AGAIN {
        setup.asked = Instant::now();
        state.act(cx, clock, Action::LookVr);
    }
    if !setup.still {
        ui.ctx().request_repaint_after(AGAIN);
    }
    let mut asked = None;
    let closed = show(ui, setup, &vr, &mut asked);
    match asked {
        Some(Press::Job(job)) => state.act(cx, clock, Action::VrJob(job)),
        Some(Press::Stop) => cx.ctl.stop_download(crate::controller::downloads::MAC_VR),
        Some(Press::Terms) => {
            let terms = vr.status.as_ref().map_or(TOOLS_TERMS, |s| s.tools.terms()).to_owned();
            if let Err(e) = crate::controller::open_url(&terms) {
                cx.toasts.push(ui.ctx(), orbiters_ui::toast::Kind::Error, format!("{e:#}"));
            }
        }
        Some(Press::Play) => {
            let go = setup.go.clone();
            *guard = None;
            drop(guard);
            return start(state, cx, clock, go);
        }
        None => {}
    }
    if closed {
        *guard = None;
    }
}

fn start(state: &mut State, cx: &Cx, clock: f64, go: Go) {
    match go {
        Go::Home(profile) => destinations::play(state, cx, clock, LaunchMode::Vr, Some(profile)),
        Go::Do(action) => state.act(cx, clock, action),
    }
}

enum Press {
    Job(VrJob),
    Stop,
    Terms,
    Play,
}

const STEPS: [&str; 5] = [
    mark("Download the parts for the headset"),
    mark("Plug the headset in"),
    mark("Turn on Developer Mode"),
    mark("Allow USB debugging in the headset"),
    mark("Install the streaming app on the headset"),
];

/// The step the person is at; past the last one when nothing lacks.
fn step(status: Option<&VrStatus>, plugged: bool) -> usize {
    match status.map(VrStatus::lacks) {
        None | Some(Some(Need::Parts)) => 0,
        Some(Some(Need::Headset)) => {
            let silent = status.is_some_and(|s| s.headset.state == Headset::None);
            if plugged && silent { 2 } else { 1 }
        }
        Some(Some(Need::Allow)) => 3,
        Some(Some(Need::App)) => 4,
        Some(None) => STEPS.len(),
    }
}

/// The dialog; whether it was closed.
fn show(ui: &Ui, setup: &mut Setup, vr: &MacVr, asked: &mut Option<Press>) -> bool {
    let ctx = ui.ctx().clone();
    let id = Id::unique(("mac-vr-setup", setup.serial));
    let at = step(vr.status.as_ref(), setup.plugged);
    let ready = at == STEPS.len();
    let title = if ready { tr("Your headset is ready") } else { tr("Get your headset ready") };
    let mut close = false;
    let response = Dialog::new(id, setup.from, title).glyph(icons::VIRTUAL_REALITY).width(520.0).footer(true).show(&ctx, |ui, part| match part {
        Part::Body => {
            for (i, name) in STEPS.iter().enumerate() {
                let old = i == 0 && i == at && vr.status.as_ref().is_some_and(VrStatus::outdated);
                heading(ui, i, at, if old { tr("Update the parts for the headset") } else { tr(name) });
                if i == at {
                    ui.horizontal_top(|ui| {
                        ui.add_space(34.0);
                        ui.vertical(|ui| body(ui, setup, vr, at, asked));
                    });
                    ui.add_space(8.0);
                }
            }
            if ready {
                ui.add_space(4.0);
                para(ui, tr("Keep the cable plugged in and the headset awake while you play."), 13.0, theme::fg_2());
                if vr.status.as_ref().and_then(|s| s.app.as_ref()).is_some_and(|app| app.known == Some(false)) {
                    ui.add_space(6.0);
                    para(ui, tr("The headset has another version of the streaming app. If VR does not start, install the one N4N0 uses."), 13.0, theme::fg_3());
                }
                failed(ui, vr, VrJob::InstallApp);
            }
            ui.add_space(6.0);
        }
        Part::Footer => {
            footer(ui, setup, vr, at, asked);
            if Button::new(tr("Close")).variant(Variant::Ghost).id_salt("mac-vr-close").show(ui).clicked() {
                close = true;
            }
        }
    });
    if close {
        dialog::close(&ctx, id);
    }
    response.closed
}

/// A step's line: done, now, or to come.
fn heading(ui: &mut Ui, i: usize, at: usize, name: &str) {
    let done = i < at;
    let color = if i == at { theme::fg() } else { theme::fg_3() };
    let room = ui.available_width() - 34.0;
    let galley = ui.painter().layout_job(Txt::new(name, 14.0).weight(if i == at { weight::SEMIBOLD } else { weight::MEDIUM }).color(color).line_height(20.0).job(room));
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), galley.size().y.max(20.0) + 8.0), Sense::hover());
    let p = ui.painter();
    let c = pos2(r.left() + 11.0, r.top() + 14.0);
    if done {
        widgets::icon(p, c, icons::CHECK_CIRCLE, 18.0, theme::accent());
    } else {
        let n = Txt::new((i + 1).to_string(), 13.0).weight(weight::SEMIBOLD).color(if i == at { theme::accent() } else { theme::fg_3() });
        widgets::text(p, c, Align2::CENTER_CENTER, &n);
    }
    p.galley(pos2(r.left() + 34.0, r.top() + 4.0), galley, color);
}

fn waiting(ui: &mut Ui, words: &str) {
    ui.add_space(8.0);
    let room = ui.available_width() - 24.0;
    let galley = ui.painter().layout_job(Txt::new(words, 13.0).color(theme::fg_3()).line_height(19.0).job(room));
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), galley.size().y), Sense::hover());
    orbiters_ui::feedback::spinner(ui.painter(), pos2(r.left() + 8.0, r.top() + 9.5), 7.0, 2.0, theme::accent());
    ui.painter().galley(pos2(r.left() + 24.0, r.top()), galley, theme::fg_3());
}

fn failed(ui: &mut Ui, vr: &MacVr, job: VrJob) {
    if let Some((_, why)) = vr.failed.as_ref().filter(|(of, _)| *of == job && vr.job.is_none()) {
        ui.add_space(8.0);
        para(ui, why, 13.0, theme::WARN);
    }
}

/// What the step `at` asks for, and how it stands.
fn body(ui: &mut Ui, setup: &Setup, vr: &MacVr, at: usize, asked: &mut Option<Press>) {
    let status = vr.status.as_ref();
    if at == 0 && status.is_none() {
        match &vr.look_failed {
            Some(why) => para(ui, why, 13.0, theme::WARN),
            None => waiting(ui, tr("Looking at what is there…")),
        }
        return;
    }
    match at {
        0 => {
            let needs = match status.map_or(0, VrStatus::to_download) {
                _ if status.is_some_and(VrStatus::outdated) => tr("N4N0 needs a newer version of what sends VRChat's picture to the headset.").to_string(),
                0 => tr("N4N0 downloads what sends VRChat's picture to the headset.").to_string(),
                bytes => tr!("N4N0 downloads what sends VRChat's picture to the headset: {size}.", size = orbiters_ui::format::bytes(bytes as f64)),
            };
            para(ui, &needs, 13.0, theme::fg_2());
            if status.is_some_and(|s| !s.tools.installed) {
                ui.add_space(4.0);
                para(ui, tr("Google's platform-tools, which reach the headset over the cable, come from Google. By downloading them you accept Google's terms."), 13.0, theme::fg_2());
                ui.add_space(8.0);
                if Button::new(tr("Read Google's terms")).icon(icons::ARROW_SQUARE_OUT).variant(Variant::Ghost).size(widgets::Size::Sm).id_salt("mac-vr-terms").show(ui).clicked() {
                    *asked = Some(Press::Terms);
                }
            }
            if vr.job == Some(VrJob::Install) {
                let words = match vr.percent {
                    Some(percent) => tr!("Downloading: {percent} %", percent = percent),
                    None => tr("Downloading…").to_string(),
                };
                waiting(ui, &words);
                if let Some(percent) = vr.percent {
                    ui.add_space(8.0);
                    // (Not the storage bar, which turns to a warning's colours as it fills.)
                    bar(ui, percent as f32 / 100.0);
                }
            }
            failed(ui, vr, VrJob::Install);
        }
        1 => {
            para(ui, tr("Use a USB cable that carries data (some only charge), and keep the headset awake."), 13.0, theme::fg_2());
            match status.map(|s| s.headset.state).unwrap_or_default() {
                Headset::Several => told(ui, tr("Several devices are plugged in: leave only the headset.")),
                Headset::Unsupported => told(ui, tr("What is plugged in is no Quest headset N4N0 knows. Unplug it and plug in your Quest.")),
                Headset::Offline | Headset::Other => told(ui, tr("The headset is there but does not answer: wake it, or unplug the cable and plug it in again.")),
                _ => {
                    waiting(ui, tr("Waiting for the headset…"));
                    if status.is_some_and(|s| s.headset.other_adb) {
                        told(ui, tr("Another program on this Mac uses USB debugging and may hold the headset: quit it (SideQuest or Android Studio, for example)."));
                    }
                }
            }
        }
        2 => {
            para(ui, tr("In the Meta Horizon app on your phone, open your headset's settings and turn on Developer Mode. It needs a free Meta developer account, which the app or Meta's site helps you make."), 13.0, theme::fg_2());
            ui.add_space(4.0);
            para(ui, tr("Then restart the headset and plug it in again."), 13.0, theme::fg_2());
            waiting(ui, tr("Waiting for the headset…"));
        }
        3 => {
            para(ui, tr("Put the headset on: it asks whether to allow USB debugging from this Mac. Choose \"Always allow\"."), 13.0, theme::fg_2());
            waiting(ui, tr("Waiting for your answer in the headset…"));
        }
        _ => {
            if let Some(model) = status.and_then(|s| s.headset.model.as_deref()).filter(|m| !m.is_empty()) {
                let line = match status.and_then(|s| s.headset.battery) {
                    Some(battery) => tr!("{headset} is connected, its battery at {percent} %.", headset = model, percent = battery),
                    None => tr!("{headset} is connected.", headset = model),
                };
                para(ui, &line, 13.0, theme::fg_2());
                ui.add_space(4.0);
            }
            para(ui, tr("OXRSys, a free app by another developer, shows VRChat in the headset. N4N0 installs it over the cable. You can remove it in Settings."), 13.0, theme::fg_2());
            if vr.job == Some(VrJob::InstallApp) {
                waiting(ui, tr("Installing it on the headset…"));
            }
            failed(ui, vr, VrJob::InstallApp);
        }
    }
    if let Some(why) = vr.look_failed.as_ref().filter(|_| !setup.still) {
        told(ui, why);
    }
}

fn told(ui: &mut Ui, words: &str) {
    ui.add_space(8.0);
    para(ui, words, 13.0, theme::WARN);
}

fn bar(ui: &mut Ui, done: f32) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 6.0), Sense::hover());
    let p = ui.painter();
    if orbiters_ui::retro::on() {
        return orbiters_ui::retro::level(p, r, done, theme::accent());
    }
    p.rect_filled(r, theme::radius(3.0), theme::white(0.07));
    p.rect_filled(Rect::from_min_size(r.min, vec2((r.width() * done.clamp(0.0, 1.0)).max(6.0), 6.0)), theme::radius(3.0), theme::accent());
}

/// The step's one button.
fn footer(ui: &mut Ui, setup: &mut Setup, vr: &MacVr, at: usize, asked: &mut Option<Press>) {
    let status = vr.status.as_ref();
    if vr.job == Some(VrJob::Install) {
        if Button::new(tr("Stop")).icon(icons::X).variant(Variant::Secondary).id_salt("mac-vr-stop").show(ui).clicked() {
            *asked = Some(Press::Stop);
        }
        ui.add_space(8.0);
        return;
    }
    let press = |ui: &mut Ui, label: &str, glyph: &'static str, variant: Variant, salt: &str, on: bool| {
        let pressed = widgets::activated_fresh(&Button::new(label).icon(glyph).variant(variant).enabled(on).id_salt(salt).show(ui));
        ui.add_space(8.0);
        pressed
    };
    let free = vr.job.is_none();
    match at {
        0 if status.is_some() => {
            let label = if vr.failed.as_ref().is_some_and(|(job, _)| *job == VrJob::Install) {
                tr("Try again")
            } else if status.is_some_and(VrStatus::outdated) {
                tr("Update")
            } else {
                tr("Download")
            };
            if press(ui, label, icons::DOWNLOAD_SIMPLE, Variant::Primary, "mac-vr-install", free) {
                *asked = Some(Press::Job(VrJob::Install));
            }
        }
        // Nothing tells a cable that only charges from a headset without Developer Mode.
        1 if status.is_some_and(|s| s.headset.state == Headset::None) && press(ui, tr("It is plugged in"), icons::ARROW_RIGHT, Variant::Secondary, "mac-vr-plugged", true) => setup.plugged = true,
        2 if press(ui, tr("Back"), icons::ARROW_LEFT, Variant::Secondary, "mac-vr-back", true) => setup.plugged = false,
        4 => {
            let label = if vr.failed.as_ref().is_some_and(|(job, _)| *job == VrJob::InstallApp) { tr("Try again") } else { tr("Install on the headset") };
            if press(ui, label, icons::DOWNLOAD_SIMPLE, Variant::Primary, "mac-vr-app", free) {
                *asked = Some(Press::Job(VrJob::InstallApp));
            }
        }
        5 => {
            if press(ui, tr("Play in VR"), icons::VIRTUAL_REALITY, Variant::Primary, "mac-vr-play", free) {
                *asked = Some(Press::Play);
            }
            if status.and_then(|s| s.app.as_ref()).is_some_and(|app| app.known == Some(false)) && press(ui, tr("Install N4N0's version"), icons::DOWNLOAD_SIMPLE, Variant::Secondary, "mac-vr-app-again", free) {
                *asked = Some(Press::Job(VrJob::InstallApp));
            }
        }
        _ => {}
    }
}

/// What is said of the headset while VRChat starts or runs in it: the words, and whether the person has something to do.
fn run_words(run: Option<VrRun>, starting: bool) -> Option<(String, bool)> {
    let Some(run) = run else {
        return starting.then(|| (tr("Connecting to the headset…").to_string(), false));
    };
    Some(match run.state {
        Stage::Starting => (tr("Connecting to the headset…").to_string(), false),
        Stage::OpenTheApp => (tr("Put the headset on and open the app there: Library, Unknown Sources, OXRSys.").to_string(), true),
        Stage::Connected | Stage::Back if starting => (tr("The headset is connected: VRChat is opening.").to_string(), false),
        Stage::Connected | Stage::Back => match run.fps.filter(|fps| *fps > 0.0) {
            Some(fps) => (tr!("VRChat is in your headset, at {fps} frames per second.", fps = fps.round() as u32), false),
            None => (tr("VRChat is in your headset.").to_string(), false),
        },
        Stage::Lost => (tr("The headset is no longer connected. VRChat waits: check the cable, wake the headset and open OXRSys in it.").to_string(), true),
        Stage::Ended if starting => return None,
        Stage::Ended => (tr("The connection to the headset has ended. Quit VRChat, then press Play in VR.").to_string(), true),
    })
}

/// The line under the Play buttons for a VRChat in the headset; whether there is one.
pub(super) fn line(ui: &mut Ui, cx: &mut Cx, state: &mut State, index: usize) -> bool {
    let starting = match state.data.game {
        Game::Starting(LaunchMode::Vr) => true,
        Game::Running(LaunchMode::Vr) => false,
        _ => return false,
    };
    let Some((words, act)) = run_words(state.data.vr.run, starting) else { return false };
    let stop = (starting && state.data.vr.waits).then(|| Button::new(tr("Stop")).icon(icons::X).variant(Variant::Secondary).size(widgets::Size::Sm).id_salt("mac-vr-stop-start"));
    let bw = stop.as_ref().map_or(0.0, |b| b.desired_width(ui) + 12.0);
    let room = (ui.available_width() - 46.0 - 14.0 - bw).max(80.0);
    let galley = ui.painter().layout_job(Txt::new(words, 13.0).color(theme::fg_2()).line_height(19.0).job(room));
    let height = (galley.size().y + 24.0).max(52.0);
    block(ui, cx, index, height, |ui, rect| {
        let p = ui.painter().clone();
        widgets::frame(&p, rect, 16.0, theme::surface_soft());
        let c = pos2(rect.left() + 26.0, rect.center().y);
        if act {
            widgets::icon(&p, c, icons::WARNING_CIRCLE, 17.0, theme::WARN);
        } else if starting {
            orbiters_ui::feedback::spinner(&p, c, 8.0, 2.0, theme::accent());
        } else {
            widgets::icon(&p, c, icons::VIRTUAL_REALITY, 18.0, theme::accent());
        }
        p.galley(pos2(rect.left() + 46.0, rect.center().y - galley.size().y * 0.5), galley, theme::fg_2());
        if let Some(stop) = stop {
            let at = Rect::from_min_size(pos2(rect.right() - 12.0 - (bw - 12.0), rect.center().y - 16.0), vec2(bw - 12.0, 32.0));
            if stop.show_at(ui, at).clicked() {
                state.act(cx, anim::time(ui.ctx()), Action::StopVrStart);
            }
        }
    });
    true
}

/// Settings, Play VRChat, on a Mac whose engine offers it: the switch, and what takes VR's parts off again. Whether `on` changed.
pub fn settings(ui: &mut Ui, cx: &Cx, launch: &mut orbiters_core::vrchat_launch::LaunchSettings) -> bool {
    let vr = &cx.snap.launcher.vr;
    let mut changed = false;
    widgets::separator(ui);
    widgets::field(
        ui,
        tr("VR on this Mac (experimental)"),
        Some(tr("Play VRChat in a Meta Quest over a USB cable, from a second Play button on Home. It is early and can be slow, and VRChat supports neither Macs nor VR this way.")),
        48.0,
        |ui| {
            if widgets::toggle(ui, "launch-mac-vr", &mut launch.mac_vr) {
                changed = true;
                if launch.mac_vr {
                    // The mode kept from before was never chosen here: VR is played once its own button was pressed.
                    launch.last_mode = LaunchMode::Desktop;
                }
            }
        },
    );
    // What there is to remove is known once asked; asked again now and then while it shows.
    let id = Id::unique("mac-vr-settings-look");
    let at = ui.ctx().data(|d| d.get_temp::<Instant>(id));
    if vr.job.is_none() && at.is_none_or(|at| at.elapsed() >= Duration::from_secs(5)) {
        ui.ctx().data_mut(|d| d.insert_temp(id, Instant::now()));
        cx.ctl.launcher(Action::LookVr);
    }
    let Some(status) = &vr.status else { return changed };
    let free = vr.job.is_none() && !matches!(cx.snap.launcher.game, Game::Running(LaunchMode::Vr) | Game::Starting(LaunchMode::Vr));
    let row = |ui: &mut Ui, job: VrJob, name: &str, about: &str, salt: &str| {
        widgets::separator(ui);
        let failed = vr.failed.as_ref().filter(|(of, _)| *of == job && vr.job.is_none()).map(|(_, why)| why.as_str());
        let label = if vr.job == Some(job) { tr("Removing…") } else { tr("Remove") };
        let button = Button::new(label).icon(icons::TRASH).variant(Variant::Secondary).enabled(free).id_salt(salt);
        let w = button.desired_width(ui);
        widgets::field(ui, name, Some(failed.unwrap_or(about)), w, |ui| {
            if widgets::activated_fresh(&button.show(ui)) {
                cx.ctl.launcher(Action::VrJob(job));
            }
        });
    };
    if status.pack.installed || status.tools.installed {
        let about = match status.on_disk() {
            0 => tr("Deletes what was downloaded for the headset from this Mac. VRChat and its settings stay.").to_string(),
            bytes => tr!("Deletes what was downloaded for the headset from this Mac: {size}. VRChat and its settings stay.", size = orbiters_ui::format::bytes(bytes as f64)),
        };
        row(ui, VrJob::Remove, tr("VR parts on this Mac"), &about, "launch-mac-vr-remove");
    }
    if status.app.as_ref().is_some_and(|app| app.installed) {
        row(ui, VrJob::RemoveApp, tr("Streaming app on the headset"), tr("Removes OXRSys from the headset that is plugged in."), "launch-mac-vr-remove-app");
    }
    changed
}
