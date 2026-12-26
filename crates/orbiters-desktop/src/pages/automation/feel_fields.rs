//! What changes what a flow feels (batch 1239): VRChat's frame rate, the connection, a pose, a phrase; what is measured of it now; and
//! what the person is told of their microphone before a flow opens it. The judging: `orbiters_n4n0_core::senses`.

use super::editor::{caption, chips_row, clip, number_row, writes};
use super::look;
use crate::ipc::N4n0Command;
use crate::pages::auto_accept::para;
use crate::pages::Cx;
use crate::senses_view::{while_muted_says, Ask, Ears, Learn, FRAMES_HERE};
use crate::state::Snapshot;
use egui::Ui;
use orbiters_i18n::{tr, tr_ctx, tr_n};
use orbiters_n4n0_core::flows::feels::feels_of;
use orbiters_n4n0_core::flows::{self, marked, Flow, More, Start};
use orbiters_n4n0_core::senses::phrases::{LETTERS_MOST, WAYS_MOST};
use orbiters_n4n0_core::senses::poses::{self, Does, Pose, NAMED};
use orbiters_n4n0_core::senses::{short, Feel, Measure, Side, FRAMES_MOST, PING_MOST};
use orbiters_ui::widgets::{self, Button, Chip, SegOption, Size, Variant};
use orbiters_ui::{icons, theme};
use std::collections::HashMap;

/// What was typed in the block's fields, by the block and the field ([`super::editor`]); these are numbered from here on.
type Texts = HashMap<(u64, u8), String>;
const LIMIT: u8 = 140;
/// Not typed: the block asked N4N0 to look at a pose, and whether N4N0 was seen to look since ([`LOOKS`]).
const SHOWS: u8 = 141;
const LOOKS: &str = "looks"; // i18n: not shown
/// The most letters of the name of a pose that was shown.
const NAME_MOST: usize = 40;
/// For how long a number must be so (seconds), offered; how long a freeze is (ms) and a silence (seconds).
const LASTS: [u16; 6] = [5, 10, 30, 60, 120, 300];
const FREEZES: [u32; 5] = [500, 1_000, 2_000, 5_000, 10_000];
const SILENCES: [u16; 5] = [3, 5, 10, 30, 60];

/// Where a start stands among the others.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Place {
    Game,
    Avatar,
    Hand,
}

/// The starts to choose from, where this computer can feel them.
pub(super) fn starts() -> Vec<(Place, Start, &'static str)> {
    let mut all = Vec::new();
    let mut add = |place, feel, label| all.push((place, Start::of_feel(feel), label));
    if FRAMES_HERE {
        add(Place::Game, Feel::LOW, tr("VRChat runs slowly"));
        add(Place::Game, Feel::LAG, tr("VRChat freezes"));
    }
    add(Place::Game, Feel::SLOW, tr("My connection gets slow"));
    add(Place::Game, Feel::SILENT, tr("My connection stops answering"));
    add(Place::Game, Feel::Dropped, tr("VRChat loses its connection"));
    add(Place::Avatar, any(Does::Sit), tr("My avatar takes a pose"));
    if orbiters_core::here::HERE.sound {
        add(Place::Hand, Feel::Said { phrases: vec![String::new()], while_muted: false, without_vrchat: false }, tr("I say something"));
    }
    all
}

/// The checks of the game and the connection.
pub(super) fn checks() -> Vec<(More, &'static str)> {
    let mut all = Vec::new();
    if FRAMES_HERE {
        all.extend(More::of_feel(Feel::LOW, false).map(|m| (m, tr("How fast VRChat runs"))));
    }
    all.extend(More::of_feel(Feel::SLOW, false).map(|m| (m, tr("How slow my connection is"))));
    all.extend(More::of_feel(Feel::SILENT, true).map(|m| (m, tr("My connection answers"))));
    all
}

pub(super) fn pose_check() -> More {
    More::Pose { pose: Pose::Any { does: Does::Sit }, not: false }
}

fn any(does: Does) -> Feel {
    Feel::Pose { pose: Pose::Any { does } }
}

/// The line of a block that starts by `feel`, its values marked.
pub(super) fn line(feel: &Feel) -> String {
    match feel {
        Feel::Level { of, side, limit, seconds } => {
            let (number, time) = (marked(&of.number(*limit)), marked(&flows::lasts(u32::from(*seconds))));
            match (of, side) {
                (Measure::Frames, Side::Under) => tr!("VRChat runs under {number} for {time}", number = number, time = time),
                (Measure::Frames, Side::Over) => tr!("VRChat runs over {number} for {time}", number = number, time = time),
                (Measure::Ping, Side::Under) => tr!("my connection's ping is under {number} for {time}", number = number, time = time),
                (Measure::Ping, Side::Over) => tr!("my connection's ping is over {number} for {time}", number = number, time = time),
            }
        }
        Feel::Hitch { ms } => tr!("VRChat freezes for {time}", time = marked(&short(*ms))),
        Feel::Stall { seconds } => tr!("my connection stops answering for {time}", time = marked(&flows::lasts(u32::from(*seconds)))),
        Feel::Dropped => tr("VRChat loses its connection").into(),
        // Without a value of its own to press, all of it is one.
        Feel::Pose { pose: Pose::Any { does } } => marked(match does {
            Does::Sit => tr("my avatar sits down, by its menu"),
            Does::Lie => tr_ctx("start", "my avatar lies down, by its menu"),
            Does::Kneel => tr("my avatar kneels down, by its menu"),
            Does::Crouch => tr("my avatar crouches down, by its menu"),
        }),
        Feel::Pose { pose } => tr!("I take the pose “{pose}”", pose = pose.name()),
        Feel::Said { phrases, .. } => {
            let mut said = phrases.iter().map(|p| p.trim()).filter(|p| !p.is_empty());
            let first = marked(&said.next().map_or_else(|| tr("these words").to_string(), |w| tr!("“{words}”", words = w)));
            match said.count() {
                0 => tr!("I say {words}", words = first),
                more => tr_n("I say {words} or {count} other", "I say {words} or {count} others", more as u64).replace("{words}", &first),
            }
        }
    }
}

/// Asks what is measured now, every second while this is drawn.
pub(super) fn look(ctx: &egui::Context, cx: &Cx) {
    let id = egui::Id::unique("flow-feel-look");
    let now = ctx.input(|i| i.time);
    let last: Option<f64> = ctx.data(|d| d.get_temp(id));
    if last.is_none_or(|at| !(0.0..1.0).contains(&(now - at))) {
        ctx.data_mut(|d| d.insert_temp(id, now));
        cx.ctl.senses(Ask::Look);
    }
    crate::pages::frame_in(ctx, 1.0);
}

/// Whether `flow` is on and goes by VRChat's frames.
pub(super) fn by_frames(flow: &Flow) -> bool {
    flow.on && feels_of(flow).any(|f| counts(&f))
}

fn counts(feel: &Feel) -> bool {
    matches!(feel, Feel::Level { of: Measure::Frames, .. } | Feel::Hitch { .. })
}

/// What is said under a flow of what it feels; `alone`: that it cannot, and nothing else matters.
pub(super) struct Line {
    pub(super) says: String,
    pub(super) alone: bool,
}

/// The microphone a phrase is heard with, by its name.
fn microphone(snap: &Snapshot) -> String {
    let chosen = &snap.settings.n4n0.mic_device;
    match &snap.n4n0.voice.mic {
        Some(name) if !name.is_empty() => name.clone(),
        _ if chosen.is_empty() => tr("the one VRChat uses").into(),
        _ => snap.mics.iter().find(|m| m.id == *chosen).map_or_else(|| tr("not connected now").into(), |m| m.name.clone()),
    }
}

/// Said where a flow that waits for a phrase is turned on, before it is: `feel`, what it waits for.
pub(super) fn opens_says(snap: &Snapshot, feel: &Feel) -> String {
    match feel {
        Feel::Said { while_muted: true, without_vrchat: true, .. } => tr!("While it is on, N4N0 listens to your microphone even while you are muted in VRChat or VRChat is closed ({microphone}). What you say stays on this computer.", microphone = microphone(snap)),
        Feel::Said { while_muted: true, .. } => tr!("While it is on and VRChat runs, N4N0 listens to your microphone even while you are muted in VRChat ({microphone}). What you say stays on this computer.", microphone = microphone(snap)),
        Feel::Said { without_vrchat: true, .. } => tr!("While it is on, N4N0 listens to your microphone even with VRChat closed ({microphone}). What you say stays on this computer.", microphone = microphone(snap)),
        _ => tr!("While it is on and VRChat runs, N4N0 listens to your microphone ({microphone}). What you say stays on this computer.", microphone = microphone(snap)),
    }
}

/// What to say under `flow` in a list: its microphone, on or not; that its frames cannot be counted.
pub(super) fn of_row(snap: &Snapshot, flow: &Flow) -> Option<Line> {
    let part = |says: String| Some(Line { says, alone: false });
    if let Some(feel) = flow.start.feel().filter(|_| flow.start.listens()) {
        if !flow.on {
            let microphone = microphone(snap);
            return part(match &feel {
                Feel::Said { while_muted: true, without_vrchat: true, .. } => tr!("Once on, it hears you even while you are muted in VRChat or VRChat is closed ({microphone})", microphone = microphone),
                Feel::Said { while_muted: true, .. } => tr!("Once on, it hears you even while you are muted in VRChat ({microphone})", microphone = microphone),
                Feel::Said { without_vrchat: true, .. } => tr!("Once on, it hears you even with VRChat closed ({microphone})", microphone = microphone),
                _ => tr!("Turning it on opens your microphone ({microphone})", microphone = microphone),
            });
        }
        return match Ears::of(snap, &feel) {
            ears @ (Ears::NotHere | Ears::Missing | Ears::Installing(_) | Ears::Failed) => Some(Line { says: ears.says(), alone: true }),
            Ears::Open => part(tr!("N4N0 listens to your microphone ({microphone})", microphone = microphone(snap))),
            ears => part(ears.says()),
        };
    }
    let why = snap.senses.now.and_then(|n| n.says()).filter(|_| by_frames(flow))?;
    Some(Line { says: why, alone: flow.start.feel().is_some_and(|f| counts(&f)) })
}

fn note(ui: &mut Ui, text: &str) {
    ui.add_space(8.0);
    para(ui, text, 12.5, theme::fg_3());
}

/// What is measured of `of` now, or why nothing is.
fn reading(ui: &mut Ui, cx: &Cx, of: Measure) {
    look(ui.ctx(), cx);
    ui.add_space(10.0);
    let now = cx.snap.senses.now.unwrap_or_default();
    let refused = now.says().filter(|_| of == Measure::Frames);
    let value = if of == Measure::Frames { now.fps } else { now.ping };
    match (refused, value) {
        (Some(why), _) => para(ui, &why, 12.5, theme::WARN),
        (None, Some(n)) => para(ui, &tr!("Now: {value}", value = of.number(n)), 13.0, theme::fg_2()),
        (None, None) if !cx.snap.vrchat.running || cx.snap.vrchat.remote => para(ui, tr("Nothing is measured while VRChat is closed."), 12.5, theme::fg_3()),
        (None, None) => para(ui, tr("Not known right now."), 12.5, theme::fg_3()),
    }
}

/// How long, of those offered and the one there is.
fn times<T: Copy + Ord + std::hash::Hash + std::fmt::Debug>(ui: &mut Ui, salt: &str, offered: &[T], is: &mut T, name: impl Fn(T) -> String) {
    let mut all = offered.to_vec();
    if !all.contains(is) {
        all.push(*is);
        all.sort_unstable();
    }
    let names: Vec<String> = all.iter().map(|t| name(*t)).collect();
    let chips = all.iter().zip(&names).map(|(t, n)| Chip::new(n).selected(*t == *is).id_salt((salt, *t))).collect();
    if let Some(at) = chips_row(ui, chips) {
        *is = all[at];
    }
}

fn level(ui: &mut Ui, cx: &Cx, texts: &mut Texts, key: u64, feel: &mut Feel, start: bool) {
    let Feel::Level { of, side, limit, seconds } = feel else { return };
    widgets::segmented(ui, "flow-feel-side", side, &[SegOption::new(Side::Under, tr_ctx("number", "Under")), SegOption::new(Side::Over, tr_ctx("number", "Over"))], false);
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        let most = if *of == Measure::Frames { FRAMES_MOST } else { PING_MOST };
        let mut n = i64::from(*limit) * flows::ONE;
        number_row(ui, texts, (key, LIMIT), &mut n, f64::from(most));
        *limit = u32::try_from((n + flows::ONE / 2) / flows::ONE).unwrap_or(0).min(most);
        ui.add_space(10.0);
        let unit = if *of == Measure::Frames { tr("frames a second") } else { tr("ms, there and back") };
        ui.label(egui::RichText::new(unit).color(theme::fg_2()).font(theme::font(13.5, theme::weight::REGULAR)));
    });
    if start {
        ui.add_space(12.0);
        caption(ui, tr("For at least"));
        times(ui, "flow-feel-lasts", &LASTS, seconds, |s| flows::lasts(u32::from(s)));
    }
    reading(ui, cx, *of);
    match (*of, start) {
        (_, true) => note(ui, tr("It starts once, and again only after the number went back well past this one.")),
        (Measure::Frames, false) => note(ui, tr("It looks at the last seconds, not at one slow picture.")),
        (Measure::Ping, false) => note(ui, tr("It looks at the last seconds, not at one slow answer.")),
    }
    if *of == Measure::Ping {
        note(ui, tr("Measured from this computer to VRChat's nearest server. The number VRChat shows is another way, to your instance."));
    }
}

/// A pose of the avatar's menu, any of a kind or one of them, or one the person shows.
fn pose(ui: &mut Ui, cx: &Cx, texts: &mut Texts, key: u64, pose: &mut Pose) {
    let does = match &*pose {
        Pose::Any { does } => Some(*does),
        Pose::One { pose } => NAMED.iter().find(|(id, ..)| id == pose).map(|(_, does, _)| *does),
        Pose::Learnt { .. } => None,
    };
    let asked = texts.contains_key(&(key, SHOWS));
    let kinds = [(Does::Sit, tr("Sits")), (Does::Lie, tr("Lies down")), (Does::Kneel, tr("Kneels")), (Does::Crouch, tr("Crouches"))];
    let shown = asked || matches!(pose, Pose::Learnt { .. });
    let mut chips: Vec<Chip<'_>> = kinds.iter().map(|(d, l)| Chip::new(l).selected(!shown && does == Some(*d)).id_salt(("flow-pose-kind", *l))).collect();
    chips.push(Chip::new(tr("One I show N4N0")).icon(icons::EYE).selected(shown).id_salt("flow-pose-shown"));
    match chips_row(ui, chips) {
        Some(at) if at < kinds.len() => {
            if asked {
                give_up(cx, texts, key);
            }
            if shown || does != Some(kinds[at].0) {
                *pose = Pose::Any { does: kinds[at].0 };
            }
        }
        Some(_) if !shown => begin(cx, texts, key),
        _ => {}
    }
    if texts.contains_key(&(key, SHOWS)) {
        return showing(ui, cx, texts, key, pose);
    }
    if let Pose::Learnt { name, .. } = pose {
        ui.add_space(12.0);
        caption(ui, tr("What you call it"));
        let width = ui.available_width();
        writes(ui, |ui| widgets::text_field(ui, "flow-pose-name", name, tr("Such as: on the sofa"), width, false));
        clip(name, NAME_MOST);
        ui.add_space(10.0);
        if Button::new(tr("Show it again")).icon(icons::EYE).variant(Variant::Secondary).size(Size::Sm).id_salt("flow-pose-again").show(ui).clicked() {
            begin(cx, texts, key);
        }
        note(ui, tr("It is known by what this avatar says of it: another avatar may say it otherwise."));
        return;
    }
    let Some(does) = does else { return };
    // Only what the menu of the avatar worn has, once it is known; one chosen for another avatar stays offered.
    let worn = cx.snap.n4n0.states.locomotion.as_ref();
    let offered = worn.map(|l| poses::offered(&l.system_id)).unwrap_or_default();
    let is = |id: &str| matches!(&*pose, Pose::One { pose } if pose == id);
    let all: Vec<(&str, &str)> = NAMED.iter().filter(|(id, d, _)| *d == does && (offered.is_empty() || offered.contains(id) || is(id))).map(|(id, _, name)| (*id, tr(name))).collect();
    ui.add_space(12.0);
    let mut chips = vec![Chip::new(tr_ctx("pose", "In any way")).selected(matches!(pose, Pose::Any { .. })).id_salt(("flow-pose", ""))];
    chips.extend(all.iter().map(|(id, name)| Chip::new(name).selected(is(id)).id_salt(("flow-pose", *id))));
    if let Some(at) = chips_row(ui, chips) {
        *pose = match at.checked_sub(1) {
            Some(i) => Pose::One { pose: all[i].0.to_string() },
            None => Pose::Any { does },
        };
    }
    ui.add_space(10.0);
    match worn {
        Some(l) => para(ui, &tr!("Your avatar has the menu of {name}: these are its poses.", name = l.system_name), 12.5, theme::fg_3()),
        None if cx.snap.vrchat.running && cx.snap.n4n0.avatar_id.is_some() => para(ui, tr("N4N0 knows no pose menu on the avatar you wear. If it takes poses in its own way, show it one."), 12.5, theme::WARN),
        None => para(ui, tr("For avatars with a menu of poses, such as GoGo Loco's."), 12.5, theme::fg_3()),
    }
}

/// N4N0 looks at what the avatar says from now on; no other block does.
fn begin(cx: &Cx, texts: &mut Texts, key: u64) {
    texts.retain(|(_, field), _| *field != SHOWS);
    texts.insert((key, SHOWS), String::new());
    cx.ctl.senses(Ask::Learn { on: true });
}

fn give_up(cx: &Cx, texts: &mut Texts, key: u64) {
    texts.remove(&(key, SHOWS));
    cx.ctl.senses(Ask::Learn { on: false });
}

/// While N4N0 looks at the pose the person takes.
fn showing(ui: &mut Ui, cx: &Cx, texts: &mut Texts, key: u64, pose: &mut Pose) {
    let looks = |texts: &Texts| texts.get(&(key, SHOWS)).is_some_and(|t| t == LOOKS);
    // What came of a look before this one is no answer.
    if cx.snap.senses.learn == Some(Learn::Waiting) {
        texts.insert((key, SHOWS), LOOKS.into());
    }
    let came = cx.snap.senses.learn.as_ref().filter(|_| looks(texts));
    ui.add_space(12.0);
    match came {
        Some(Learn::Pose { held }) => {
            let name = match &*pose { Pose::Learnt { name, .. } if !name.trim().is_empty() => name.clone(), _ => tr("My pose").to_string() };
            *pose = Pose::Learnt { name, held: held.clone() };
            give_up(cx, texts, key);
            ui.ctx().request_repaint();
        }
        Some(Learn::Nothing) => {
            para(ui, tr("N4N0 saw no pose. It can only know one that your avatar's menu puts it in, not how you stand in VR."), 13.0, theme::WARN);
            ui.add_space(10.0);
            if Button::new(tr("Show it again")).icon(icons::EYE).variant(Variant::Secondary).size(Size::Sm).id_salt("flow-pose-again").show(ui).clicked() {
                begin(cx, texts, key);
            }
        }
        _ if !cx.snap.vrchat.running => {
            para(ui, tr("Open VRChat first: N4N0 looks at the avatar you wear there."), 13.0, theme::WARN);
            stop(ui, cx, texts, key);
        }
        _ => {
            para(ui, tr("Now take the pose in VRChat, from your avatar's menu, and stay in it for two seconds."), 13.0, theme::fg());
            stop(ui, cx, texts, key);
        }
    }
}

fn stop(ui: &mut Ui, cx: &Cx, texts: &mut Texts, key: u64) {
    ui.add_space(10.0);
    if Button::new(tr("Cancel")).variant(Variant::Ghost).size(Size::Sm).id_salt("flow-pose-stop").show(ui).clicked() {
        give_up(cx, texts, key);
    }
}

fn said(ui: &mut Ui, cx: &Cx, feel: &mut Feel) {
    // The microphone first: what the person is told of it is not under what they write.
    look::line(ui, icons::MICROPHONE, &opens_says(cx.snap, feel), None, theme::fg());
    ui.add_space(8.0);
    let ears = Ears::of(cx.snap, feel);
    match ears {
        Ears::Missing => {
            para(ui, &ears.says(), 12.5, theme::fg_2());
            ui.add_space(8.0);
            if Button::new(tr("Install (490 MB)")).icon(icons::DOWNLOAD_SIMPLE).variant(Variant::Primary).size(Size::Sm).id_salt("flow-ears-install").show(ui).clicked() {
                cx.ctl.n4n0(N4n0Command::InstallVoice);
            }
            ui.add_space(12.0);
        }
        Ears::NotHere | Ears::Installing(_) | Ears::Failed => {
            para(ui, &ears.says(), 12.5, if matches!(ears, Ears::Installing(_)) { theme::fg_2() } else { theme::WARN });
            ui.add_space(12.0);
        }
        Ears::Asleep | Ears::Muted | Ears::GettingReady | Ears::Open => {}
    }
    let Feel::Said { phrases, while_muted, without_vrchat } = feel else { return };
    if phrases.is_empty() {
        phrases.push(String::new());
    }
    caption(ui, tr("What you will say"));
    let (mut gone, more) = (None, phrases.len() > 1);
    for (i, phrase) in phrases.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let width = ui.available_width() - if more { 40.0 } else { 0.0 };
            writes(ui, |ui| widgets::text_field(ui, ("flow-phrase", i), phrase, tr("Such as: lights off"), width, false));
            clip(phrase, LETTERS_MOST);
            if more && widgets::activated(&widgets::IconButton::new(icons::X, tr("Remove")).size(32.0, 13.0).id_salt(("flow-phrase-less", i)).show(ui)) {
                gone = Some(i);
            }
        });
        ui.add_space(6.0);
    }
    if let Some(i) = gone {
        phrases.remove(i);
    }
    if phrases.len() < WAYS_MOST && phrases.iter().all(|p| !p.trim().is_empty()) && chips_row(ui, vec![Chip::new(tr("Another way to say it")).icon(icons::PLUS).id_salt("flow-phrase-more")]).is_some() {
        phrases.push(String::new());
    }
    note(ui, tr("Two or three words work best. N4N0 may miss one, or hear it in something close to it."));
    ui.add_space(12.0);
    widgets::segmented(ui, "flow-said-muted", while_muted, &[SegOption::new(false, tr("Only when not muted")), SegOption::new(true, tr("Muted too"))], false);
    note(ui, while_muted_says(*while_muted));
    ui.add_space(12.0);
    widgets::segmented(ui, "flow-said-without", without_vrchat, &[SegOption::new(false, tr("While VRChat runs")), SegOption::new(true, tr("Without VRChat too"))], false);
}

/// What changes a start.
pub(super) fn start(ui: &mut Ui, cx: &Cx, texts: &mut Texts, key: u64, start: &mut Start) {
    let Some(mut feel) = start.feel() else { return };
    match &mut feel {
        Feel::Level { .. } => level(ui, cx, texts, key, &mut feel, true),
        Feel::Hitch { ms } => {
            caption(ui, tr("For at least"));
            times(ui, "flow-feel-freeze", &FREEZES, ms, short);
            reading(ui, cx, Measure::Frames);
            note(ui, tr("A freeze while a world loads does not count."));
        }
        Feel::Stall { seconds } => {
            caption(ui, tr("For at least"));
            times(ui, "flow-feel-silence", &SILENCES, seconds, |s| flows::lasts(u32::from(s)));
            reading(ui, cx, Measure::Ping);
        }
        Feel::Pose { pose: p } => pose(ui, cx, texts, key, p),
        Feel::Said { .. } => said(ui, cx, &mut feel),
        Feel::Dropped => {}
    }
    *start = Start::of_feel(feel);
}

/// What changes a check.
pub(super) fn check(ui: &mut Ui, cx: &Cx, texts: &mut Texts, key: u64, more: &mut More) {
    let Some((mut feel, mut not)) = more.feel() else { return };
    let so = |ui: &mut Ui, not: &mut bool, yes: &str, no: &str| {
        widgets::segmented(ui, "flow-feel-not", not, &[SegOption::new(false, yes), SegOption::new(true, no)], false);
    };
    match &mut feel {
        Feel::Level { .. } => level(ui, cx, texts, key, &mut feel, false),
        Feel::Stall { .. } => {
            so(ui, &mut not, tr_ctx("connection", "It does not answer"), tr_ctx("connection", "It answers"));
            reading(ui, cx, Measure::Ping);
        }
        Feel::Pose { pose: p } => {
            so(ui, &mut not, tr("In this pose"), tr("Not in this pose"));
            ui.add_space(12.0);
            pose(ui, cx, texts, key, p);
        }
        Feel::Hitch { .. } | Feel::Dropped | Feel::Said { .. } => {}
    }
    if let Some(now) = More::of_feel(feel, not) {
        *more = now;
    }
}

#[cfg(test)]
#[path = "feel_tests.rs"]
mod tests;
