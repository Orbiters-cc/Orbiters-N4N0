//! Home's launch options (batch 1129 E1): the button beside the Play heading, and the dialog it opens, where every launch
//! option VRChat documents (docs.vrchat.com/docs/launch-options, read on 2026-11-29) is chosen with a control of its own and
//! its one-line explanation, per VRChat profile (the same choice as Home's chips), with what Orbiters sets itself shown as
//! such and the command line it all makes. Kept in the settings (`orbiters_core::vrchat_launch::LaunchOptions`), given by
//! every start of the app (`controller/launcher.rs`, `controller/travel.rs`).

use super::{states, Cx, State};
use egui::{pos2, vec2, Align2, Id, Rect, Sense, Ui};
use orbiters_core::launcher::LaunchMode;
use orbiters_core::vrchat_launch::{self, ExtraProblem, Field, LaunchOptions, Problem, VideoDecoding};
use orbiters_i18n::{tr, tr_ctx};
use orbiters_ui::dialog::{self, Dialog, Part};
use orbiters_ui::{icons, shared};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, SegOption};
use std::collections::BTreeMap;

/// The dialog while it is out: what it grew from, the profile shown, and each profile's options as changed here.
pub(crate) struct Open {
    serial: u64,
    origin: Rect,
    profile: u32,
    drafts: BTreeMap<u32, Draft>,
    /// The picture in this Mac's headset, once changed here (every profile's).
    quality: Option<orbiters_core::mac_vr::Quality>,
}

/// A profile's options being changed, with the text of each typed field as typed (a number half typed stays).
#[derive(Clone, Default)]
struct Draft {
    options: LaunchOptions,
    width: String,
    height: String,
    monitor: String,
    fps: String,
    affinity: String,
    midi: String,
    trackers: String,
    /// A typed number that is no number.
    not_number: bool,
}

fn number(v: Option<u32>) -> String {
    v.map(|v| v.to_string()).unwrap_or_default()
}

impl Draft {
    fn of(options: LaunchOptions) -> Self {
        Draft {
            width: number(options.screen_width),
            height: number(options.screen_height),
            monitor: number(options.monitor),
            fps: number(options.fps),
            affinity: options.affinity.clone().unwrap_or_default(),
            midi: options.midi.clone().unwrap_or_default(),
            trackers: options.ignore_trackers.clone().unwrap_or_default(),
            options,
            not_number: false,
        }
    }

    /// What is wrong, the first thing: a word where a number goes, else a value VRChat cannot be given.
    fn said(&self) -> Option<Said> {
        if self.not_number {
            return Some(Said::NotNumber);
        }
        self.options.problem().map(Said::Problem)
    }

    /// The typed fields read into the options.
    fn read(&mut self) {
        let mut wrong = false;
        let mut num = |t: &str| -> Option<u32> {
            let t = t.trim();
            if t.is_empty() {
                return None;
            }
            let n = t.parse().ok();
            wrong |= n.is_none();
            n
        };
        let o = &mut self.options;
        o.screen_width = num(&self.width);
        o.screen_height = num(&self.height);
        o.monitor = num(&self.monitor);
        o.fps = num(&self.fps);
        let text = |t: &str| (!t.trim().is_empty()).then(|| t.trim().to_string());
        o.affinity = text(&self.affinity);
        o.midi = text(&self.midi);
        o.ignore_trackers = text(&self.trackers);
        self.not_number = wrong;
    }
}

/// What the dialog says is wrong.
#[derive(Clone, Debug, PartialEq)]
enum Said {
    NotNumber,
    Problem(Problem),
}

const ORIGIN_ID: &str = "launcher-options";

/// The Options button beside the Play heading, its left end at `left`, centred on `y`; a dot while the profile Home chose has
/// options of its own. Opens the dialog.
pub(super) fn button(ui: &mut Ui, cx: &Cx, state: &mut State, left: f32, y: f32) {
    let profile = chosen(state);
    let changed = !cfg!(target_os = "macos") && cx.snap.settings.launch.chosen(profile).changed();
    let b = widgets::Button::new(tr_ctx("launch", "Options")).icon(icons::SLIDERS_HORIZONTAL).variant(widgets::Variant::Ghost).size(widgets::Size::Sm).id_salt(ORIGIN_ID);
    let w = b.desired_width(ui);
    let at = Rect::from_min_size(pos2(left, y - 16.0), vec2(w, 32.0));
    let hint = if changed { tr("VRChat's launch options for this profile: some are your own") } else { tr("VRChat's launch options for this profile") };
    let open = state.options.as_ref().map(|o| o.serial);
    let alpha = open.map_or(1.0, |s| dialog::source_alpha(ui.ctx(), id(s)));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(at));
    child.multiply_opacity(alpha);
    let button = b.hint(hint).show_at(&mut child, at);
    if changed {
        // The accent's dot at the button's top right, as a count badge sits.
        let c = pos2(at.right() - 6.0, at.top() + 7.0);
        shared::along(child.painter(), button.id, |p| {
            p.circle_filled(c, 4.5, theme::ink_950());
            p.circle_filled(c, 3.2, theme::accent());
        });
    }
    if button.clicked() {
        match &state.options {
            Some(o) if dialog::is_closing(ui.ctx(), id(o.serial)) => dialog::reopen(ui.ctx(), id(o.serial)),
            Some(_) => {}
            None => {
                state.options_serial += 1;
                state.options = Some(Open { serial: state.options_serial, origin: at, profile, drafts: BTreeMap::new(), quality: None });
            }
        }
    }
}

/// Screenshots: the dialog out, from where the Options button is in a 1440-wide window, `extra` typed.
pub(super) fn stand_in(state: &mut State, extra: Option<&str>) {
    let profile = chosen(state);
    state.options_serial += 1;
    let mut drafts = BTreeMap::new();
    if let Some(extra) = extra {
        let mut d = Draft::default();
        d.options.extra = extra.to_string();
        drafts.insert(profile, d);
    }
    state.options = Some(Open { serial: state.options_serial, origin: Rect::from_min_size(pos2(110.0, 560.0), vec2(96.0, 32.0)), profile, drafts, quality: None });
}

fn id(serial: u64) -> Id {
    Id::unique(("launcher-options-dialog", serial))
}

/// The profile Home's chips chose.
fn chosen(state: &State) -> u32 {
    let offered = states::profiles(&state.data, state.added_profile);
    states::next_here(&offered, state.chosen_profile)
}

/// The dialog, while it is out. Call once per frame Home shows.
pub fn show(ui: &mut Ui, cx: &mut Cx, state: &mut State) {
    let Some(open) = state.options.as_mut() else { return };
    let ctx = ui.ctx().clone();
    let did = id(open.serial);
    let saved = &cx.snap.settings.launch;
    let offered = states::profiles(&state.data, state.added_profile);
    let mut profile = open.profile;
    for p in offered.iter().map(|p| p.profile).chain([profile]) {
        open.drafts.entry(p).or_insert_with(|| Draft::of(saved.chosen(p)));
    }
    let mut save = false;
    let mut cancel = false;
    let subtitle = tr("How Play starts VRChat on the profile chosen. Applies at its next start.");
    let response = Dialog::new(did, open.origin, tr("Launch options")).glyph(icons::SLIDERS_HORIZONTAL).subtitle(subtitle).width(720.0).footer(true).show(&ctx, |ui, part| match part {
        Part::Body => {
            if offered.len() > 1 && !cfg!(target_os = "macos") {
                profiles(ui, &offered, &mut profile);
            }
            if cx.snap.launcher.vr.offers_quality(saved) {
                group(ui, tr("VR"));
                let mut quality = open.quality.unwrap_or(saved.mac_vr_quality);
                if super::mac_vr::quality(ui, "launch-options-mac-vr-quality", &mut quality) {
                    open.quality = Some(quality);
                }
            }
            // (The rest is said to Steam, and a Mac's VRChat is not started by it.)
            if cfg!(target_os = "macos") {
                return;
            }
            let draft = open.drafts.entry(profile).or_insert_with(|| Draft::of(saved.chosen(profile)));
            body(ui, saved, profile, draft);
            draft.read();
            let mut with = saved.clone();
            with.choose(profile, draft.options.clone());
            preview(ui, &with, profile, draft.said());
        }
        Part::Footer => {
            let any_problem = !cfg!(target_os = "macos") && open.drafts.values().any(|d| d.said().is_some());
            let mut b = widgets::Button::new(tr("Save")).variant(widgets::Variant::Primary).enabled(!any_problem).id_salt("launch-options-save");
            if any_problem {
                b = b.hint(tr("Correct what is marked in red first"));
            }
            if b.show(ui).clicked() {
                save = true;
            }
            if widgets::Button::new(tr("Cancel")).variant(widgets::Variant::Ghost).id_salt("launch-options-cancel").show(ui).clicked() {
                cancel = true;
            }
            // Why Save waits, in sight whatever the body is scrolled to: this profile's first, else another's.
            let said = open.drafts.get(&profile).and_then(Draft::said).or_else(|| open.drafts.values().find_map(Draft::said)).filter(|_| any_problem);
            match said {
                Some(said) => {
                    ui.add_space(12.0);
                    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
                    let words = problem_words(&said);
                    widgets::icon(ui.painter(), pos2(r.left() + 8.0, r.center().y), icons::WARNING_CIRCLE, 14.0, theme::DANGER);
                    widgets::text_truncated(ui.painter(), pos2(r.left() + 22.0, r.center().y), Align2::LEFT_CENTER, &Txt::new(words.as_str(), 12.5).color(theme::DANGER), r.width() - 22.0);
                    ui.interact(r, Id::unique("launch-options-said"), Sense::hover()).on_hover_text(words);
                }
                None => ui.add_space(ui.available_width() - 1.0),
            }
        }
    });
    open.profile = profile;
    // The profile shown here is Home's choice too.
    if profile != chosen(state) && offered.iter().any(|p| p.profile == profile) {
        state.chosen_profile = Some(profile);
    }
    let Some(open) = state.options.as_mut() else { return };
    if save {
        let mut new = cx.snap.settings.clone();
        for (p, d) in open.drafts.iter().filter(|_| !cfg!(target_os = "macos")) {
            new.launch.choose(*p, d.options.clone());
        }
        new.launch.mac_vr_quality = open.quality.unwrap_or(new.launch.mac_vr_quality);
        cx.ctl.save_changes(&cx.snap.settings, &new);
        dialog::close(&ctx, did);
    } else if cancel {
        dialog::close(&ctx, did);
    }
    if response.closed {
        state.options = None;
    }
}

/// The profile choice, as Home's chips.
fn profiles(ui: &mut Ui, offered: &[orbiters_core::launcher::GameProfile], profile: &mut u32) {
    let caption = Txt::new(tr("VRChat profile"), 12.5).weight(weight::MEDIUM).color(theme::fg_3());
    let caption_w = widgets::text_size(ui, &caption).x + 14.0;
    let labels: Vec<String> = offered.iter().map(super::hero::chip_label).collect();
    let widths: Vec<f32> = offered.iter().zip(&labels).map(|(p, l)| widgets::Chip::new(l).icon(icons::USER).selected(p.profile == *profile).width(ui)).collect();
    let room = ui.available_width() - caption_w;
    let (places, h) = widgets::flow(&widths, room.max(120.0), 32.0, 8.0);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), h.max(32.0)), Sense::hover());
    widgets::text(ui.painter(), pos2(rect.left(), rect.top() + 16.0), Align2::LEFT_CENTER, &caption);
    for (i, at) in places.iter().enumerate() {
        let r = Rect::from_min_size(pos2(rect.left() + caption_w + at.x, rect.top() + at.y), vec2(widths[i], 32.0));
        let p = &offered[i];
        if widgets::Chip::new(&labels[i]).icon(icons::USER).selected(p.profile == *profile).id_salt(("launch-options-profile", p.profile)).show_at(ui, r).pressed {
            *profile = p.profile;
        }
    }
}

/// A group's heading.
fn group(ui: &mut Ui, title: &str) {
    ui.add_space(4.0);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::hover());
    widgets::text(ui.painter(), pos2(r.left(), r.center().y), Align2::LEFT_CENTER, &Txt::caps(title));
}

/// A row: its name, VRChat's own words for it (the argument, in monospace) and what it does; the control on the right.
fn row(ui: &mut Ui, name: &str, arg: &str, about: &str, control_w: f32, control: impl FnOnce(&mut Ui)) {
    let width = ui.available_width();
    let text_w = (width - control_w - 24.0).max(160.0);
    let name_g = ui.painter().layout_job(Txt::new(name, 13.5).weight(weight::MEDIUM).job(text_w));
    let arg_t = Txt::new(arg, 11.5).mono().color(theme::fg_3());
    let arg_g = ui.painter().layout_job(arg_t.job(text_w));
    let about_g = ui.painter().layout_job(Txt::new(about, 12.0).color(theme::fg_3()).line_height(18.0).job(text_w));
    let text_h = name_g.size().y + 2.0 + arg_g.size().y + 2.0 + about_g.size().y;
    let h = text_h.max(36.0) + 20.0;
    let (rect, _) = ui.allocate_exact_size(vec2(width, h), Sense::hover());
    let p = ui.painter();
    let mut y = rect.center().y - text_h * 0.5;
    p.galley(pos2(rect.left(), y), name_g.clone(), theme::fg());
    y += name_g.size().y + 2.0;
    p.galley(pos2(rect.left(), y), arg_g.clone(), theme::fg_3());
    y += arg_g.size().y + 2.0;
    p.galley(pos2(rect.left(), y), about_g, theme::fg_3());
    let control_rect = Rect::from_min_max(pos2(rect.right() - control_w, rect.top()), rect.max);
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(control_rect).layout(egui::Layout::right_to_left(egui::Align::Center)));
    control(&mut child);
}

/// A number or a word typed, with what it is when nothing is typed.
fn typed(ui: &mut Ui, salt: &str, value: &mut String, hint: &str, width: f32, bad: bool) {
    let r = widgets::text_field(ui, salt, value, hint, width, true);
    if bad {
        ui.painter().rect_stroke(r.rect.expand2(vec2(12.0, 0.0)).intersect(ui.max_rect()), theme::radius(12.0), egui::Stroke::new(1.5, theme::DANGER), egui::StrokeKind::Outside);
    }
}

fn priority_name(level: i8) -> &'static str {
    match level {
        -2 => tr("Idle"),
        -1 => tr("Below normal"),
        0 => tr("Normal"),
        1 => tr("Above normal"),
        _ => tr("High"),
    }
}

/// Every group of options.
fn body(ui: &mut Ui, saved: &vrchat_launch::LaunchSettings, profile: u32, d: &mut Draft) {
    let perf = saved.performance;
    let default = tr_ctx("launch option", "Default");
    let o = d.options.clone();
    let bad_num = |t: &str| !t.trim().is_empty() && t.trim().parse::<u32>().is_err();
    let out = |v: Option<u32>, r: std::ops::RangeInclusive<u32>| v.is_some_and(|v| !r.contains(&v));

    group(ui, tr("Display"));
    let size_hint = |v: u32| orbiters_i18n::tr!("{default} ({value})", default = default, value = v);
    let tiny = saved.tiny_window_on(profile);
    row(ui, tr("Window width"), "-screen-width N", tr("The game's window, in pixels. In VR, without one, the tiny window of the performance options."), 160.0, |ui| {
        let hint = if tiny { size_hint(saved.window_width) } else { default.to_string() };
        let bad = bad_num(&d.width);
        typed(ui, "launch-options-width", &mut d.width, &hint, 150.0, bad || out(o.screen_width, vrchat_launch::SCREEN));
    });
    row(ui, tr("Window height"), "-screen-height N", tr("Its height, in pixels."), 160.0, |ui| {
        let hint = if tiny { size_hint(saved.window_height) } else { default.to_string() };
        let bad = bad_num(&d.height);
        typed(ui, "launch-options-height", &mut d.height, &hint, 150.0, bad || out(o.screen_height, vrchat_launch::SCREEN));
    });
    let mut full = d.options.fullscreen;
    row(ui, tr("Full screen"), "-screen-fullscreen 0|1", tr("Whether the desktop game fills the screen."), 300.0, |ui| {
        let options = [SegOption::new(None, default), SegOption::new(Some(false), tr("Window")), SegOption::new(Some(true), tr("Full screen"))];
        widgets::segmented(ui, "launch-options-full", &mut full, &options, true);
    });
    d.options.fullscreen = full;
    row(ui, tr("Screen"), "-monitor N", tr("The screen the game opens on, counted from 1."), 160.0, |ui| {
        let bad = bad_num(&d.monitor);
        typed(ui, "launch-options-monitor", &mut d.monitor, default, 150.0, bad || out(o.monitor, vrchat_launch::MONITORS));
    });
    row(ui, tr("Frame cap"), "--fps=N", tr("Frames per second at most. On the desktop VRChat's own is 90; in VR, the headset's refresh."), 160.0, |ui| {
        let hint = if perf && saved.fps > 0 { size_hint(saved.fps) } else { default.to_string() };
        let bad = bad_num(&d.fps);
        typed(ui, "launch-options-fps", &mut d.fps, &hint, 150.0, bad || out(o.fps, vrchat_launch::FPS));
    });

    group(ui, tr("Processor and graphics"));
    for (salt, name, arg, about, value, from_perf) in [
        ("launch-options-priority", tr("VRChat's priority"), "--process-priority=N", tr("How Windows shares the processor with VRChat. High can take time from SteamVR and make the headset stutter."), &mut d.options.process_priority, saved.process_priority),
        ("launch-options-main-thread", tr("Main thread priority"), "--main-thread-priority=N", tr("The thread VRChat's world runs on, on the same scale."), &mut d.options.main_thread_priority, saved.main_thread_priority),
    ] {
        let mut level = value.map_or(-3.0, |v| v.clamp(-2, 2) as f32);
        // What the default is, said under it (the slider's own word has no room for it).
        let about = if perf { format!("{about} {}", orbiters_i18n::tr!("By default: {value}.", value = priority_name(from_perf.clamp(-2, 2)))) } else { about.to_string() };
        row(ui, name, arg, &about, 300.0, |ui| {
            let words = move |v: f32| if v < -2.5 { default.to_string() } else { priority_name(v.round() as i8).to_string() };
            if widgets::slider(ui, salt, &mut level, -3.0..=2.0, 1.0, words) {
                *value = (level > -2.5).then(|| level.round() as i8);
            }
        });
    }
    let mut decoding = d.options.video_decoding;
    row(ui, tr("Video decoding"), "--enable-hw-video-decoding · --disable-hw-video-decoding", tr("Videos in worlds decoded by the graphics card, or by the processor (slower)."), 330.0, |ui| {
        let options = [SegOption::new(None, default), SegOption::new(Some(VideoDecoding::Hardware), tr("Graphics card")), SegOption::new(Some(VideoDecoding::Software), tr("Processor"))];
        widgets::segmented(ui, "launch-options-video", &mut decoding, &options, true);
    });
    d.options.video_decoding = decoding;
    row(ui, tr("Processor threads"), "--affinity=HEX", tr("Only the threads of this mask, in hexadecimal (FF: the first 8). For some AMD processors; it can slow VRChat down when misused."), 160.0, |ui| {
        typed(ui, "launch-options-affinity", &mut d.affinity, tr("All"), 150.0, o.problem() == Some(Problem::Affinity));
    });
    row(ui, tr("AMD stutter workaround"), "--enable-amd-stutter-workaround", tr("A rendering workaround for stutters on AMD graphics cards. VRChat advises against it but for testing."), 60.0, |ui| {
        widgets::toggle(ui, "launch-options-amd", &mut d.options.amd_stutter_workaround);
    });

    group(ui, tr("Devices"));
    row(ui, tr("MIDI device"), "--midi=NAME", tr("The MIDI device whose name contains this, in any case. One word, without spaces."), 200.0, |ui| {
        typed(ui, "launch-options-midi", &mut d.midi, tr("None"), 190.0, o.problem() == Some(Problem::Midi));
    });
    row(ui, tr("Ignored trackers"), "--ignore-trackers=A,B", tr("The serial numbers of trackers whose tracking is ignored, separated by commas."), 200.0, |ui| {
        typed(ui, "launch-options-trackers", &mut d.trackers, tr("None"), 190.0, o.problem() == Some(Problem::Trackers));
    });

    group(ui, tr("Creators and debugging"));
    for (salt, name, arg, about, on) in [
        ("launch-options-debug-gui", tr("Debug menu shortcuts"), "--enable-debug-gui", tr("The keyboard shortcuts of VRChat's debug menus."), &mut d.options.debug_gui),
        ("launch-options-sdk-log", tr("More logging"), "--enable-sdk-log-levels", tr("Much more in VRChat's log. Its log grows very large and VRChat may slow down: not to leave on."), &mut d.options.sdk_log_levels),
        ("launch-options-udon-log", tr("Udon debug logging"), "--enable-udon-debug-logging", tr("Udon's heap and stack in the log when a world's scripts fail. Not to leave on."), &mut d.options.udon_debug_logging),
        ("launch-options-watch-worlds", tr("Watch worlds"), "--watch-worlds", tr("Joins every world the SDK's Build & Test makes, as soon as it is built."), &mut d.options.watch_worlds),
        ("launch-options-watch-avatars", tr("Watch avatars"), "--watch-avatars", tr("A test avatar you wear changes to its newer build as soon as the SDK makes one."), &mut d.options.watch_avatars),
        ("launch-options-world-checks", tr("Server checks of worlds"), "--enforce-world-server-checks", tr("Worlds are processed by VRChat's servers before you may enter, to see whether yours pass."), &mut d.options.enforce_world_server_checks),
        ("launch-options-registry", tr("Leave vrchat:// links alone"), "--skip-registry-install", tr("VRChat does not register its links in Windows nor show its installation helper."), &mut d.options.skip_registry_install),
    ] {
        row(ui, name, arg, about, 60.0, |ui| {
            widgets::toggle(ui, salt, on);
        });
    }

    group(ui, tr("Set by Orbiters"));
    managed(ui);

    group(ui, tr("Extra arguments"));
    let bad_extra = vrchat_launch::extra_arguments(&d.options.extra).err();
    let w = ui.available_width();
    let r = widgets::text_field(ui, "launch-options-extra", &mut d.options.extra, tr("Any other option, as you would type it in Steam"), w, true);
    if bad_extra.is_some() {
        ui.painter().rect_stroke(r.rect.expand2(vec2(12.0, 0.0)), theme::radius(12.0), egui::Stroke::new(1.5, theme::DANGER), egui::StrokeKind::Outside);
    }
}

/// What Orbiters gives VRChat itself: each with why it is not chosen here.
fn managed(ui: &mut Ui) {
    for (arg, about) in [
        ("--no-vr", tr("The Play button you press: Play in Desktop adds it, Play in VR does not.")),
        ("--profile=N", tr("Home's VRChat profile, chosen above and under the Play buttons.")),
        ("vrchat://launch?…", tr("The place chosen on Home, which VRChat starts into.")),
        ("--osc=…", tr("Orbiters talks with VRChat over OSC on its usual ports: changing them would cut N4N0's features off.")),
    ] {
        let width = ui.available_width();
        let about_g = ui.painter().layout_job(Txt::new(about, 12.0).color(theme::fg_3()).line_height(18.0).job(width - 230.0));
        let h = about_g.size().y.max(18.0) + 12.0;
        let (rect, _) = ui.allocate_exact_size(vec2(width, h), Sense::hover());
        let p = ui.painter();
        widgets::icon(p, pos2(rect.left() + 8.0, rect.top() + 15.0), icons::LOCK_SIMPLE, 13.0, theme::fg_4());
        widgets::text_truncated(p, pos2(rect.left() + 24.0, rect.top() + 15.0), Align2::LEFT_CENTER, &Txt::new(arg, 11.5).mono().color(theme::fg_2()), 196.0);
        p.galley(pos2(rect.left() + 230.0, rect.top() + 6.0), about_g, theme::fg_3());
    }
}

/// What is wrong, in words.
fn problem_words(said: &Said) -> String {
    let Said::Problem(problem) = said else { return tr("A number is expected where something else is typed.").into() };
    match problem {
        Problem::Range(Field::ScreenWidth | Field::ScreenHeight) => tr("A window is 64 to 16384 pixels on each side.").into(),
        Problem::Range(Field::Monitor) => tr("Screens are counted from 1 to 16.").into(),
        Problem::Range(Field::Fps) => tr("The frame cap is 10 to 1000 frames per second.").into(),
        Problem::Range(Field::Priority) => tr("Priorities go from -2 to 2.").into(),
        Problem::Affinity => tr("The threads' mask is 1 to 16 hexadecimal digits (0 to 9, A to F), not all zero.").into(),
        Problem::Midi => tr("The MIDI device's name is one word of letters, digits, dots, dashes or underscores.").into(),
        Problem::Trackers => tr("Serial numbers are letters, digits, dots, dashes or underscores, separated by commas.").into(),
        Problem::Extra(ExtraProblem::Unclosed) => tr("A quote is opened and not closed in the extra arguments.").into(),
        Problem::Extra(ExtraProblem::Space(arg)) => orbiters_i18n::tr!("{arg} has a space: VRChat would take it as two arguments.", arg = arg),
        Problem::Extra(ExtraProblem::Character(arg)) => orbiters_i18n::tr!("{arg} has a character that cannot be passed to VRChat.", arg = arg),
        Problem::Extra(ExtraProblem::Managed(arg)) => orbiters_i18n::tr!("{arg} is set by Orbiters itself.", arg = arg),
        Problem::Extra(ExtraProblem::Covered(arg)) => orbiters_i18n::tr!("{arg} has its own control above: choose it there.", arg = arg),
    }
}

/// The command line VRChat is given, in VR and on the desktop, read only; or what to correct.
fn preview(ui: &mut Ui, with: &vrchat_launch::LaunchSettings, profile: u32, problem: Option<Said>) {
    group(ui, tr("What VRChat is given"));
    if let Some(problem) = problem {
        let w = ui.available_width();
        let g = ui.painter().layout_job(Txt::new(problem_words(&problem), 12.5).color(theme::DANGER).job(w - 24.0));
        let (r, _) = ui.allocate_exact_size(vec2(w, g.size().y + 4.0), Sense::hover());
        widgets::icon(ui.painter(), pos2(r.left() + 8.0, r.top() + 9.0), icons::WARNING_CIRCLE, 14.0, theme::DANGER);
        ui.painter().galley(pos2(r.left() + 24.0, r.top() + 1.0), g, theme::DANGER);
    }
    let modes: &[(LaunchMode, &str)] = if vrchat_launch::VR_HERE { &[(LaunchMode::Vr, tr("In VR")), (LaunchMode::Desktop, tr("On the desktop"))] } else { &[(LaunchMode::Desktop, tr("On the desktop"))] };
    for (mode, label) in modes {
        let line = vrchat_launch::command_line(&vrchat_launch::arguments_on(*mode, with, Vec::new(), profile, None));
        let line = if line.is_empty() { tr("(nothing)").to_string() } else { line };
        let w = ui.available_width();
        let g = ui.painter().layout_job(Txt::new(format!("{label}: {line}"), 11.5).mono().color(theme::fg_3()).job(w - 24.0)); // i18n: not shown (VRChat's options)
        let (r, _) = ui.allocate_exact_size(vec2(w, g.size().y + 16.0), Sense::hover());
        ui.painter().rect_filled(r, theme::radius(10.0), theme::ink_750());
        ui.painter().galley(pos2(r.left() + 12.0, r.top() + 8.0), g, theme::fg_3());
        ui.interact(r, Id::unique(("launch-options-line", *mode == LaunchMode::Vr)), Sense::hover());
    }
}
