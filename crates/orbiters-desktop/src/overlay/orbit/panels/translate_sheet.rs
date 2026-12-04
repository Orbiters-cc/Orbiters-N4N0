//! Translation's sheet, from All tools: live translation of the text seen in VR, turned on or off, who translates, into
//! which language, and what it is doing now in one plain line. Laid out as the sheet of settings is (a row's name and
//! what it is about down the left, its choices on the right), so it reads as one family with it.

use super::*;
use crate::state::{ModelHeld, ProcessUsage, TranslateState, TranslateStatus};
use orbiters_core::settings::{TranslateProvider, TranslateShow};
use orbiters_i18n::{mark, tr, tr_ctx};

const ROW_ON: usize = 0;
const ROW_WHO: usize = 1;
const ROW_INTO: usize = 2;
const ROW_ENGLISH: usize = 3;
/// In a headset only: in the world, or through a frame held in the hand (batch 1130 M round 10). The desktop reads VRChat's window.
const ROW_WHERE: usize = 4;
/// The On button's width: it says how starting goes on it (batch 1203), Off the rest.
const ON_W: f32 = 522.0;

/// What it is doing: under the last row of choices.
fn row_status(desktop: bool) -> usize {
    if desktop {
        ROW_WHERE
    } else {
        ROW_WHERE + 1
    }
}

/// The translation model's memory (batch 1203), under the status.
fn row_memory(desktop: bool) -> usize {
    row_status(desktop) + 1
}

/// Orbiters' notice and its I agree, under the rows. In a headset, where the Where row is, it takes the memory row's place
/// while it is asked (no model of ours is in memory then), so that the sheet keeps its height.
fn row_notice(desktop: bool) -> usize {
    if desktop {
        row_memory(true) + 1
    } else {
        row_memory(false)
    }
}

/// Orbiters asked about and not agreed to yet: its notice is up.
fn asking(f: &TranslateFacts) -> bool {
    f.provider == TranslateProvider::Orbiters && !f.agreed
}

fn row(i: usize) -> f32 {
    8.0 + i as f32 * 76.0
}
const X: f32 = 276.0;
const HIGH: f32 = 58.0;

/// What can be pressed on this sheet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TranslatePick {
    On(bool),
    Provider(TranslateProvider),
    /// The next language, or the one before.
    Into(bool),
    KeepEnglish(bool),
    /// Where translations show in a headset.
    Show(TranslateShow),
    /// The Translate tile by VRChat's camera: on or off.
    Camera(bool),
    /// Accepts that, with Orbiters translating, the text seen in VR is sent to Orbiters.
    Agree,
}

/// What the sheet draws.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TranslateFacts {
    pub enabled: bool,
    pub provider: TranslateProvider,
    /// The language translated into, a website tag.
    pub target: String,
    pub keep_english: bool,
    pub agreed: bool,
    /// Where translations show in a headset, and whether the Translate tile by VRChat's camera is on.
    pub show: TranslateShow,
    pub camera: bool,
    pub status: TranslateStatus,
    /// Orbiters' processes as the footprint measures them (`crate::footprint_view`; every second while the page shows):
    /// the model's memory line reads its process's row (batch 1203).
    pub usage: Vec<ProcessUsage>,
}

/// The languages one can translate into: the app's five, then others common around VRChat. Each in its own name.
pub const TARGETS: [(&str, &str); 10] = [("en", "English"), ("fr", "Français"), ("ja", "日本語"), ("es", "Español"), ("pt-BR", "Português (Brasil)"), ("de", "Deutsch"), ("ko", "한국어"), ("zh-Hans", "简体中文"), ("ru", "Русский"), ("it", "Italiano")]; // i18n: not shown (languages in their own names)

/// The language after (or before) `now` in [`TARGETS`].
pub fn target_after(now: &str, after: bool) -> &'static str {
    let at = TARGETS.iter().position(|(t, _)| t.eq_ignore_ascii_case(now)).unwrap_or(0);
    let n = TARGETS.len();
    TARGETS[if after { (at + 1) % n } else { (at + n - 1) % n }].0
}

pub fn target_name(tag: &str) -> &'static str {
    TARGETS.iter().find(|(t, _)| t.eq_ignore_ascii_case(tag)).map_or(TARGETS[0].1, |(_, n)| n)
}

pub(super) fn translate_items(facts: &Facts) -> Vec<Item> {
    let f = &facts.translate;
    let mut out = Vec::new();
    // On says how starting goes, on the button itself (batch 1203); Off beside it.
    let y = row(ROW_ON) + 4.0;
    out.push(Item { action: Action::Set(Pick::Translate(TranslatePick::On(true))), rect: r(X, y, ON_W, HIGH), look: Look::TranslateOn });
    out.push(Item { action: Action::Set(Pick::Translate(TranslatePick::On(false))), rect: r(X + ON_W + 12.0, y, 1000.0 - X - ON_W - 12.0, HIGH), look: Look::Choice { icon: icons::PROHIBIT, label: tr_ctx("switch", "Off"), on: !f.enabled } });
    let mut choices = |i: usize, list: Vec<(TranslatePick, &'static str, &'static str, bool)>| {
        let w = (1000.0 - X - 12.0 * (list.len() as f32 - 1.0)) / list.len() as f32;
        for (n, (pick, icon, label, on)) in list.into_iter().enumerate() {
            out.push(Item { action: Action::Set(Pick::Translate(pick)), rect: r(X + n as f32 * (w + 12.0), row(i) + 4.0, w, HIGH), look: Look::Choice { icon, label, on } });
        }
    };
    choices(
        ROW_WHO,
        vec![
            (TranslatePick::Provider(TranslateProvider::ThisComputer), icons::CPU, tr("This computer"), f.provider == TranslateProvider::ThisComputer),
            (TranslatePick::Provider(TranslateProvider::Address), icons::BROADCAST, tr("AI server"), f.provider == TranslateProvider::Address),
            (TranslatePick::Provider(TranslateProvider::Orbiters), icons::N4N0_MARK, tr("Orbiters"), f.provider == TranslateProvider::Orbiters),
        ],
    );
    choices(ROW_ENGLISH, vec![(TranslatePick::KeepEnglish(true), icons::CHECK, tr("Leave English"), f.keep_english), (TranslatePick::KeepEnglish(false), icons::TEXT_T, tr("Translate it too"), !f.keep_english)]);
    if !facts.desktop {
        choices(
            ROW_WHERE,
            vec![
                (TranslatePick::Show(TranslateShow::World), icons::GLOBE, tr("In the world"), f.show == TranslateShow::World),
                (TranslatePick::Show(TranslateShow::Hand), icons::FRAME_CORNERS, tr("Hand-held frame"), f.show == TranslateShow::Hand),
            ],
        );
    }
    let y = row(ROW_INTO) + 4.0;
    out.push(Item { action: Action::Set(Pick::Translate(TranslatePick::Into(false))), rect: r(X, y + 1.0, 56.0, 56.0), look: Look::Step(false) });
    out.push(Item { action: Action::Idle, rect: r(X + 64.0, y, 1000.0 - X - 128.0, HIGH), look: Look::TranslateTarget });
    out.push(Item { action: Action::Set(Pick::Translate(TranslatePick::Into(true))), rect: r(1000.0 - 56.0, y + 1.0, 56.0, 56.0), look: Look::Step(true) });
    if f.provider == TranslateProvider::Orbiters && !f.agreed {
        out.push(Item { action: Action::Set(Pick::Translate(TranslatePick::Agree)), rect: r(1000.0 - 220.0, row(row_notice(facts.desktop)), 220.0, HIGH), look: Look::Choice { icon: icons::CHECK, label: tr("I agree"), on: false } });
    }
    out
}

/// When the page last asked (Unix ms).
static ASKED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The page shows: the service measures Orbiters' processes every second while this keeps coming (at most every second).
pub fn watch(backend: &dyn crate::backend::Backend) {
    use std::sync::atomic::Ordering;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis() as u64;
    if now.saturating_sub(ASKED.load(Ordering::Relaxed)) >= 1_000 {
        ASKED.store(now, Ordering::Relaxed);
        backend.watch_translation();
    }
}

/// How the On button looks: off (a plain choice), on its way, on, or stopped by a problem.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnTone {
    Off,
    Busy,
    On,
    Problem,
}

/// What the On button says (batch 1203, Enzo: "people are always confused when they don't see the translations
/// automatically appearing"): the stage starting is at, as it happens, with what it usually takes beside it, then that it is
/// on and what it found; or what stopped it and what to do.
#[derive(Clone, Debug, PartialEq)]
pub struct OnButton {
    pub title: String,
    pub detail: Option<String>,
    pub tone: OnTone,
}

/// What each stage usually takes on this computer of record (`examples/translate_start.rs --parallel --cycles 3`, batch
/// 1203), seconds: the text reader read into memory (0.7-1.5 s with the runtime), the built-in translator's model (2.7 s
/// quiet, 4.6-5.2 s with builds running), a first look at the screen (0.5-0.7 s for a sign of five lines; 9.6 s for 162
/// lines in a busy world, Enzo's log of 2026-12-03).
pub const USUAL_READER_S: u32 = 1;
pub const USUAL_MODEL_S: u32 = 4;
pub const USUAL_LOOK_S: u32 = 1;

/// A stage's name with the seconds it has taken so far, once that is worth saying (two or more).
fn with_seconds(title: String, seconds: u32) -> String {
    if seconds >= 2 {
        orbiters_i18n::tr!("{what} {seconds} s", what = title, seconds = seconds)
    } else {
        title
    }
}

fn percent(done: u64, total: u64) -> u32 {
    if total > 0 {
        (done as f64 / total as f64 * 100.0).round().min(100.0) as u32
    } else {
        0
    }
}

/// The On button now.
pub fn on_button(f: &TranslateFacts) -> OnButton {
    let busy = |title: String, detail: String| OnButton { title: with_seconds(title, f.status.state_s), detail: Some(detail), tone: OnTone::Busy };
    // A download says its percentage instead of its seconds.
    let downloading = |title: String, detail: String| OnButton { title, detail: Some(detail), tone: OnTone::Busy };
    let on = |title: &str, detail: Option<String>| OnButton { title: tr(title).to_string(), detail, tone: OnTone::On };
    let problem = |title: &str, detail: String| OnButton { title: tr(title).to_string(), detail: Some(detail), tone: OnTone::Problem };
    if !f.enabled {
        return OnButton { title: tr_ctx("switch", "On").to_string(), detail: None, tone: OnTone::Off };
    }
    let s = &f.status;
    match &s.state {
        TranslateState::Off | TranslateState::Starting => busy(tr("Starting…").to_string(), orbiters_i18n::tr!("Loading the text reader: about {seconds} s", seconds = USUAL_READER_S)),
        TranslateState::Downloading { done, total } => downloading(
            orbiters_i18n::tr!("Downloading the text reader · {pct} %", pct = percent(*done, *total)),
            tr("Once only, about 40 MB: under a minute on most connections").to_string(),
        ),
        TranslateState::DownloadingTranslator { done, total } => downloading(
            orbiters_i18n::tr!("Downloading the translator · {pct} %", pct = percent(*done, *total)),
            tr("Once only, 632 MB: a few minutes. The screen is read meanwhile.").to_string(),
        ),
        TranslateState::LoadingTranslator => busy(
            tr("Loading the translator…").to_string(),
            orbiters_i18n::tr!("About 1 GB into memory: usually {seconds} s. Reading the screen meanwhile.", seconds = USUAL_MODEL_S),
        ),
        TranslateState::Looking if s.looks == 0 => busy(tr("Reading the screen…").to_string(), orbiters_i18n::tr!("A first look: about {seconds} s, longer with much text in view", seconds = USUAL_LOOK_S)),
        TranslateState::Looking if s.shown == 0 && s.lines == 0 => on(mark("On: no text found yet"), Some(tr("Look at a sign or the chat: text in view is translated.").to_string())),
        TranslateState::Looking | TranslateState::Translating(_) => {
            let detail = match &s.first_line {
                Some(line) if s.shown == 0 => orbiters_i18n::tr!("Found “{line}”: its translation is on its way", line = line),
                Some(line) => orbiters_i18n::tr!("First found: “{line}”", line = line),
                None => orbiters_i18n::tr_n("{count} translation shown", "{count} translations shown", s.shown as u64),
            };
            on(mark("On: translating"), Some(detail))
        }
        TranslateState::Waking => busy(tr("Waking the translator…").to_string(), tr("The AI app is loading its model: its first answer takes longer.").to_string()),
        TranslateState::Paused => on(mark("On: paused"), Some(tr("While a menu covers the view.").to_string())),
        // Through a pane (batch 1130 M round 10): on, waiting for it to be aimed and held still.
        TranslateState::Aim { camera: false } => on(mark("On: through the frame"), Some(tr("Aim the frame in your free hand at text and hold it still.").to_string())),
        TranslateState::Aim { camera: true } => on(mark("On: by VRChat's camera"), Some(tr("Hold VRChat's camera still on the text: what its picture shows is translated on it.").to_string())),
        TranslateState::NeedsAgreement => problem(mark("Waiting for you"), tr("Agree below to translate with Orbiters, or choose This computer.").to_string()),
        TranslateState::NeedsAddress => problem(mark("No AI server address"), tr("Type it in Orbiters' Settings, Translation, or choose This computer.").to_string()),
        TranslateState::NoLocalTranslator => problem(mark("No translator on this computer"), tr("Start LM Studio or Ollama with a model, or choose Orbiters.").to_string()),
        TranslateState::NoMemory { free_mb, needs_mb } => problem(
            mark("Not enough memory"),
            orbiters_i18n::tr!("{free} free, the translator needs {needs}: close a program, or choose Orbiters.", free = crate::footprint_view::mb(*free_mb as f32), needs = crate::footprint_view::mb(*needs_mb as f32)),
        ),
        TranslateState::NoVrchat => problem(mark("VRChat not found"), tr("Start VRChat on the desktop, its window on the screen: it is read from there.").to_string()),
        TranslateState::Problem { key, .. } => {
            let k = key.as_str();
            if k == mark("The text reader could not be downloaded.") || k == mark("The built-in translator could not be downloaded.") {
                problem(mark("Download failed"), tr("Check the connection, then turn it Off and On again.").to_string())
            } else if k == mark("SteamVR does not show the headset's view.") {
                problem(mark("No view to read"), tr("SteamVR shows no headset view: restart SteamVR, then turn it Off and On again.").to_string())
            } else if k == mark("VRChat's window cannot be read here.") {
                problem(mark("No window to read"), tr("Windows does not let VRChat's window be captured here.").to_string())
            } else {
                problem(mark("Stopped by a problem"), tr(k).to_string())
            }
        }
    }
}

/// The translation model's memory line (batch 1203, Enzo: "show the memory usage when the local translation model is running
/// and make it easy [...] to see it go to 0% 0mb usage when he turns the translation off"): what the process that holds it
/// has taken beyond its own memory before translation was turned on, with that process's processor and graphics card shares
/// while it works; "0 MB · stopped" once it was let go. Who translates elsewhere is said instead: no memory here.
pub fn memory_line(f: &TranslateFacts) -> String {
    use crate::footprint_view::mb;
    match f.provider {
        TranslateProvider::Orbiters => return tr("Translated on Orbiters' server: no translation model in this computer's memory.").to_string(),
        TranslateProvider::Address => return tr("Translated by the AI server at its address: its model is in that computer's memory.").to_string(),
        TranslateProvider::ThisComputer if f.enabled && f.status.server.is_some() => {
            return tr("Translated by the AI app on this computer: its model is in the app's memory, not Orbiters'.").to_string();
        }
        TranslateProvider::ThisComputer => {}
    }
    let Some(model) = &f.status.model else {
        return tr("Translation model: 0 MB · stopped").to_string();
    };
    let row = f.usage.iter().find(|u| u.role == model.role);
    let held = match (row, model.before_mb) {
        (Some(r), Some(before)) => Some((r.memory_mb - before).max(0.0)),
        _ => None,
    };
    let process = if model.role == "overlay" { tr("the SteamVR overlay") } else { tr("the panels beside VRChat's menus") }; // i18n: not shown (a process's role)
    match model.held {
        ModelHeld::Released if held.is_none_or(|m| m < RELEASED_MB) => tr("Translation model: 0 MB · stopped").to_string(),
        ModelHeld::Released => orbiters_i18n::tr!("Translation model: stopped, {size} still going back to the system", size = mb(held.unwrap_or(0.0))),
        ModelHeld::Loading => match held {
            Some(m) => orbiters_i18n::tr!("Translation model: loading, {size} in memory so far", size = mb(m)),
            None => tr("Translation model: loading into memory").to_string(),
        },
        ModelHeld::InMemory => {
            let size = held.map_or_else(|| tr("measuring…").to_string(), mb);
            let cores = crate::footprint_view::cores();
            match row {
                Some(r) => orbiters_i18n::tr!(
                    "Translation model: {size} in memory · CPU {cpu} % · GPU {gpu} ({process})",
                    size = size,
                    cpu = format!("{:.0}", r.cpu_percent / cores.max(1.0)),
                    gpu = r.gpu_percent.map_or_else(|| crate::footprint_view::NONE.to_string(), |g| format!("{g:.0} %")),
                    process = process
                ),
                None => orbiters_i18n::tr!("Translation model: {size} in memory", size = size),
            }
        }
    }
}

/// What the process keeps after the model went that is not the model: ONNX Runtime's library and what it sets up once,
/// 20 MB after the first Off and within 1.1 MB of that after every later one (`examples/translate_start.rs --cycles 3
/// --off-within-mb 8`, batch 1203). Below this, the model's memory reads as nothing.
pub const RELEASED_MB: f32 = 32.0;

/// The status in plain words: what it does now, or what it waits for.
pub fn status_words(f: &TranslateFacts) -> String {
    // Off, but on by VRChat's camera while it is open: what it does there.
    if !f.enabled && !(f.camera && f.status.state != TranslateState::Off) {
        return tr("Off. Turn it on to see signs and chat in your language.").to_string();
    }
    let s = &f.status;
    match &s.state {
        TranslateState::Off | TranslateState::Starting => tr("Starting…").to_string(),
        TranslateState::Downloading { done, total } => {
            let pct = if *total > 0 { (*done as f64 / *total as f64 * 100.0).round() as u32 } else { 0 };
            orbiters_i18n::tr!("Downloading the text reader: {pct} %", pct = pct)
        }
        TranslateState::DownloadingTranslator { done, total } => {
            let pct = if *total > 0 { (*done as f64 / *total as f64 * 100.0).round() as u32 } else { 0 };
            orbiters_i18n::tr!("No AI app answers here: downloading the built-in translator, {pct} %", pct = pct)
        }
        TranslateState::Looking if s.shown > 0 => orbiters_i18n::tr_n("{count} translation shown", "{count} translations shown", s.shown as u64),
        TranslateState::Looking => tr("Looking for text to translate.").to_string(),
        TranslateState::Translating(n) => {
            let words = orbiters_i18n::tr_n("Translating {count} line…", "Translating {count} lines…", *n as u64);
            match s.waited_s.filter(|w| *w >= 2) {
                Some(w) => orbiters_i18n::tr!("{what} ({seconds} s)", what = words, seconds = w),
                None => words,
            }
        }
        TranslateState::Waking => tr("Waking the translator: the AI app is loading its model.").to_string(),
        TranslateState::Paused => tr("Paused while a menu is open.").to_string(),
        TranslateState::Aim { camera: true } => tr("Hold VRChat's camera still on the text: what its picture shows is translated on it.").to_string(),
        TranslateState::Aim { camera: false } => tr("Aim the frame in your free hand at text and hold it still.").to_string(),
        TranslateState::NeedsAgreement => tr("Orbiters translates once you agree below.").to_string(),
        TranslateState::NeedsAddress => tr("Type the AI server's address in Orbiters' Settings, Translation.").to_string(),
        TranslateState::NoLocalTranslator => tr("No AI app answers on this computer. Start LM Studio or Ollama with a model, or choose Orbiters.").to_string(),
        TranslateState::LoadingTranslator => tr("Loading the translator…").to_string(),
        TranslateState::NoMemory { .. } => tr("Not enough memory").to_string(),
        TranslateState::NoVrchat => tr("VRChat not found").to_string(),
        TranslateState::Problem { key, .. } => tr(key).to_string(),
    }
}

/// How translations follow VRChat's world as you move, and why they drift when they do (batch 1130 M round 11).
pub fn world_words(f: &TranslateFacts) -> Option<&'static str> {
    use crate::state::WorldFollow;
    if !f.enabled {
        return None;
    }
    Some(match f.status.world {
        WorldFollow::Unknown => return None,
        WorldFollow::Waiting => tr("World following: asking your avatar for N4N0's world anchor…"),
        WorldFollow::Eyes => tr("World following: N4N0's eyes anchor on your avatar."),
        WorldFollow::Head => tr("World following: N4N0's head anchor on your avatar. Upload it with a newer N4N0 for the eyes anchor."),
        WorldFollow::NoAnchor => tr("World following: no N4N0 anchor on this avatar. Translations follow your sticks only, and drift as you move."),
    })
}

/// Advice when the AI server's model is too small to translate signs well.
pub fn small_model_advice(f: &TranslateFacts) -> Option<String> {
    let model = f.status.small_model.as_ref().filter(|_| f.enabled && f.provider != TranslateProvider::Orbiters)?;
    Some(orbiters_i18n::tr!("{model} is a small model and translates signs poorly. TranslateGemma 4B or Qwen3 8B translate better.", model = model))
}

/// The notice shown before Orbiters translates.
pub fn orbiters_notice() -> &'static str {
    tr("With Orbiters, the text you see in VR, other people's chat included, is sent to Orbiters to be translated.")
}

/// The notice of the app's own Settings, which agrees for both: VR, and VRChat's window on the desktop.
pub fn orbiters_notice_both() -> &'static str {
    tr("With Orbiters, the text you see in VR or in VRChat's window, other people's chat included, is sent to Orbiters to be translated.")
}

/// The same where it is said: on the desktop it is VRChat's window that is read (REQUEST15 item 2).
pub fn orbiters_notice_on(desktop: bool) -> &'static str {
    if desktop {
        tr("With Orbiters, the text VRChat's window shows, other people's chat included, is sent to Orbiters to be translated.")
    } else {
        orbiters_notice()
    }
}

pub(super) fn draw_translate(p: &Painter, facts: &Facts) {
    let mut rows = vec![
        (ROW_ON, tr("Translation"), tr("Text you see, in your language, where it is")),
        (ROW_WHO, tr("Translator"), tr("Who translates what is read")),
        (ROW_INTO, tr("Into"), tr("The language you read")),
        (ROW_ENGLISH, tr("English"), tr("VRChat's menus and most names")),
    ];
    if !facts.desktop {
        rows.push((ROW_WHERE, tr("Where translations show"), tr("Over all text in view, or only what a frame in your hand aims at")));
    }
    rows.push((row_status(facts.desktop), tr("Now"), tr("What it is doing")));
    let f = &facts.translate;
    // The memory row, unless Orbiters' notice has its place (in a headset, while Orbiters is asked about).
    let memory_shown = row_notice(facts.desktop) != row_memory(facts.desktop) || !asking(f);
    if memory_shown {
        rows.push((row_memory(facts.desktop), tr("Memory"), tr("What translation holds on this computer")));
    }
    for (i, name, about) in rows {
        let y = row(i);
        p.text(pos2(26.0, y + 15.0), Align2::LEFT_CENTER, name, look::font(20.0, weight::BOLD), look::label());
        let mut job = egui::text::LayoutJob::simple(about.to_string(), look::font(15.0, weight::MEDIUM), look::label(), X - 40.0);
        job.wrap.max_rows = 2;
        p.galley(pos2(26.0, y + 28.0), p.layout_job(job), look::label());
    }
    let y = row(row_status(facts.desktop));
    let mut job = egui::text::LayoutJob::simple(status_words(f), look::font(19.0, weight::SEMIBOLD), look::label(), 1000.0 - X);
    job.wrap.max_rows = 2;
    let status = p.layout_job(job);
    let under_status = y + 6.0 + status.size().y + 4.0;
    p.galley(pos2(X, y + 6.0), status, look::label());
    if let Some(advice) = small_model_advice(f) {
        // Under the status, whole, above the memory row (batch 1130 M: at the status's +66 its two lines ran into the memory
        // line): the largest size from 16 down to 13 at which it fits there.
        // The row under the status is the memory's, or in VR the notice's while Orbiters asks.
        let room = row(row_status(facts.desktop) + 1) + 2.0 - under_status;
        let galley = [16.0, 15.0, 14.0, 13.0]
            .into_iter()
            .map(|size| p.layout_job(egui::text::LayoutJob::simple(advice.clone(), look::font(size, weight::MEDIUM), look::muted(), 1000.0 - X)))
            .find(|g| g.size().y <= room)
            .unwrap_or_else(|| {
                let mut job = egui::text::LayoutJob::simple(advice.clone(), look::font(13.0, weight::MEDIUM), look::muted(), 1000.0 - X);
                job.wrap.max_rows = 2;
                p.layout_job(job)
            });
        p.galley(pos2(X, under_status), galley, look::muted());
    }
    if memory_shown {
        let at = row(row_memory(facts.desktop));
        let mut job = egui::text::LayoutJob::simple(memory_line(f), look::font(17.0, weight::MEDIUM), look::label(), 1000.0 - X);
        job.wrap.max_rows = 2;
        let memory = p.layout_job(job);
        let under_memory = at + 6.0 + memory.size().y + 6.0;
        p.galley(pos2(X, at + 6.0), memory, look::label());
        // Under the memory line: which way translations follow the world (round 11), so a drift has its reason in sight. Not
        // with Orbiters' notice, which has that place.
        if let Some(world) = world_words(f).filter(|_| !asking(f)) {
            let mut job = egui::text::LayoutJob::simple(world.to_string(), look::font(15.0, weight::MEDIUM), look::muted(), 1000.0 - X);
            job.wrap.max_rows = 2;
            p.galley(pos2(X, under_memory), p.layout_job(job), look::muted());
        }
    }
    if asking(f) {
        let mut job = egui::text::LayoutJob::simple(orbiters_notice_on(facts.desktop).to_string(), look::font(16.0, weight::MEDIUM), look::muted(), 1000.0 - X - 240.0);
        job.wrap.max_rows = 3;
        p.galley(pos2(X, row(row_notice(facts.desktop)) + 2.0), p.layout_job(job), look::muted());
    }
}

/// The On button: lit while on (or on its way), the stage it is at in bold and what it usually takes, or what it found, below.
pub(super) fn draw_on(p: &Painter, rect: Rect, facts: &Facts, hovered: bool, pressed: bool) {
    let b = on_button(&facts.translate);
    let radius = look::radius(14.0);
    let (fill, ink, icon) = match b.tone {
        OnTone::Off => (if pressed { look::TILE_DOWN } else if hovered { look::TILE_HOVER } else { look::TILE }, look::label(), icons::GLOBE),
        OnTone::Busy => (look::ACCENT_SOFT, look::label(), icons::HOURGLASS_MEDIUM),
        OnTone::On => (look::accent(), look::on_accent(), icons::GLOBE),
        OnTone::Problem => (theme::mix(theme::WARN, look::TILE, 0.72), look::label(), icons::WARNING_CIRCLE),
    };
    p.rect_filled(rect, radius, fill);
    if b.tone == OnTone::Problem {
        p.rect_stroke(rect, radius, Stroke::new(2.0, theme::WARN), egui::StrokeKind::Inside);
    }
    let title_font = look::font(19.0, weight::SEMIBOLD);
    let Some(detail) = &b.detail else {
        let wide = p.layout_no_wrap(b.title.clone(), title_font.clone(), ink).size().x;
        let left = rect.center().x - (wide + 34.0) / 2.0;
        widgets::icon(p, pos2(left + 12.0, rect.center().y), icon, 24.0, ink);
        p.text(pos2(left + 34.0, rect.center().y), Align2::LEFT_CENTER, &b.title, title_font, ink);
        return;
    };
    let tint = if b.tone == OnTone::Problem { theme::WARN } else { ink };
    widgets::icon(p, pos2(rect.left() + 26.0, rect.center().y), icon, 24.0, tint);
    let text_w = rect.width() - 56.0;
    p.text(pos2(rect.left() + 48.0, rect.top() + 19.0), Align2::LEFT_CENTER, fit(p, &b.title, &title_font, text_w), title_font, ink);
    // The detail steps down to 12 px before it is cut: what a stage usually takes is the point of it.
    let small = [14.0, 13.0, 12.0]
        .into_iter()
        .map(|size| look::font(size, weight::MEDIUM))
        .find(|font| p.layout_no_wrap(detail.clone(), font.clone(), ink).size().x <= text_w)
        .unwrap_or_else(|| look::font(12.0, weight::MEDIUM));
    p.text(pos2(rect.left() + 48.0, rect.top() + 41.0), Align2::LEFT_CENTER, fit(p, detail, &small, text_w), small, ink.gamma_multiply(0.82));
}

pub(super) fn draw_target(p: &Painter, rect: Rect, facts: &Facts) {
    draw_stepper_name(p, rect, icons::GLOBE, target_name(&facts.translate.target));
}

pub(super) fn translate_caption(action: Action, desktop: bool) -> Option<(String, String)> {
    let (a, b) = match action {
        Action::Translate => (tr("Translation"), tr("Signs and chat in your language, laid over the text where it is.")),
        Action::Set(Pick::Translate(TranslatePick::Provider(TranslateProvider::ThisComputer))) => (tr("This computer"), tr("An AI app here (LM Studio, Ollama): nothing leaves your computer.")),
        Action::Set(Pick::Translate(TranslatePick::Provider(TranslateProvider::Address))) => (tr("AI server"), tr("An AI server on your network, at the address set in Orbiters' Settings.")),
        Action::Set(Pick::Translate(TranslatePick::Provider(TranslateProvider::Orbiters))) => (tr("Orbiters"), orbiters_notice_on(desktop)),
        Action::Set(Pick::Translate(TranslatePick::Into(_))) => (tr("Into"), tr("The language translations are written in.")),
        Action::Set(Pick::Translate(TranslatePick::Camera(true))) => (tr("Translate"), tr("What VRChat's camera shows is translated on its picture. Hold it still on the text.")),
        Action::Set(Pick::Translate(TranslatePick::Camera(false))) => (tr("Stop translating"), tr("The camera goes back to being only a camera.")),
        Action::Set(Pick::Translate(TranslatePick::Show(TranslateShow::World))) => (tr("In the world"), tr("Every text in view is read, its translation laid over it where it is.")),
        Action::Set(Pick::Translate(TranslatePick::Show(TranslateShow::Hand))) => {
            (tr("Hand-held frame"), tr("A frame in your free hand: aim it at a sign and hold it still. Only what you see through it is translated."))
        }
        _ => return None,
    };
    Some((a.to_string(), b.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_language_steps_round() {
        assert_eq!(target_after("en", true), "fr");
        assert_eq!(target_after("en", false), "it");
        assert_eq!(target_after("pt-br", true), "de", "tags match whatever their case");
        assert_eq!(target_after("xx", true), "fr", "an unknown language starts from English");
    }

    #[test]
    fn the_sheet_offers_each_choice_and_asks_before_orbiters() {
        let mut facts = Facts { sheet: Some(Sheet::Translate), ..Facts::default() };
        facts.translate = TranslateFacts { enabled: true, provider: TranslateProvider::Orbiters, target: "fr".into(), keep_english: true, agreed: false, status: TranslateStatus::default(), ..Default::default() };
        let items = translate_items(&facts);
        let picks: Vec<_> = items.iter().filter_map(|i| if let Action::Set(Pick::Translate(p)) = i.action { Some(p) } else { None }).collect();
        for p in [
            TranslatePick::On(true),
            TranslatePick::On(false),
            TranslatePick::Provider(TranslateProvider::ThisComputer),
            TranslatePick::Provider(TranslateProvider::Orbiters),
            TranslatePick::Into(true),
            TranslatePick::Show(TranslateShow::World),
            TranslatePick::Show(TranslateShow::Hand),
            TranslatePick::Agree,
        ] {
            assert!(picks.contains(&p), "{p:?}");
        }
        // Everything on the page, the agreement's button under the status included.
        assert!(items.iter().all(|i| i.rect.bottom() <= 576.0), "{:?}", items.iter().map(|i| i.rect.bottom()).fold(0.0, f32::max));
        // On the desktop VRChat's window is read: no frame to hold.
        let desk = Facts { desktop: true, ..facts.clone() };
        assert!(!translate_items(&desk).iter().any(|i| matches!(i.action, Action::Set(Pick::Translate(TranslatePick::Show(_))))));
        facts.translate.agreed = true;
        assert!(!translate_items(&facts).iter().any(|i| i.action == Action::Set(Pick::Translate(TranslatePick::Agree))), "asked once");
        // Nothing overlaps.
        let items = translate_items(&facts);
        for (i, a) in items.iter().enumerate() {
            for b in &items[i + 1..] {
                assert!(!a.rect.intersects(b.rect) || a.rect.intersect(b.rect).area() < 1.0, "{:?} {:?}", a.action, b.action);
            }
        }
    }

    #[test]
    fn the_status_says_what_it_waits_for() {
        let mut f = TranslateFacts { enabled: true, ..Default::default() };
        f.status.state = TranslateState::Downloading { done: 50, total: 200 };
        assert!(status_words(&f).contains("25"));
        f.status.state = TranslateState::NoLocalTranslator;
        assert!(status_words(&f).contains("LM Studio"));
        f.status.world = crate::state::WorldFollow::NoAnchor;
        assert!(world_words(&f).is_some_and(|w| w.contains("no N4N0 anchor")));
        f.status.world = crate::state::WorldFollow::Eyes;
        assert!(world_words(&f).is_some_and(|w| w.contains("eyes anchor")));
        f.status.state = TranslateState::Aim { camera: false };
        assert!(status_words(&f).contains("frame"));
        f.enabled = false;
        assert!(status_words(&f).starts_with("Off"));
        assert_eq!(world_words(&f), None, "nothing to follow while off");
        // Off, but by VRChat's camera: what it does there.
        f.camera = true;
        f.status.state = TranslateState::Aim { camera: true };
        assert!(status_words(&f).contains("camera"), "{}", status_words(&f));
    }

    /// Batch 1203: the On button says each stage of starting as it happens, with what it usually takes, then that it is on
    /// and what it found (or that nothing was found yet), and every way it can stop with what to do.
    #[test]
    fn the_on_button_says_each_stage_and_what_stops_it() {
        let mut f = TranslateFacts { enabled: false, ..Default::default() };
        let b = on_button(&f);
        assert_eq!((b.title.as_str(), b.detail.is_none(), b.tone), ("On", true, OnTone::Off), "off: a plain On");
        f.enabled = true;
        let stage = |f: &TranslateFacts| {
            let b = on_button(f);
            (b.title, b.detail.unwrap_or_default(), b.tone)
        };
        let cases: Vec<(TranslateState, &str, &str, OnTone)> = vec![
            (TranslateState::Off, "Starting…", "about 1 s", OnTone::Busy),
            (TranslateState::Starting, "Starting…", "text reader", OnTone::Busy),
            (TranslateState::Downloading { done: 10, total: 40 }, "text reader · 25 %", "Once only", OnTone::Busy),
            (TranslateState::DownloadingTranslator { done: 316, total: 632 }, "translator · 50 %", "632 MB", OnTone::Busy),
            (TranslateState::LoadingTranslator, "Loading the translator…", "usually 4 s", OnTone::Busy),
            (TranslateState::Looking, "Reading the screen…", "first look", OnTone::Busy),
            (TranslateState::Waking, "Waking the translator…", "AI app", OnTone::Busy),
            (TranslateState::NoLocalTranslator, "No translator on this computer", "LM Studio", OnTone::Problem),
            (TranslateState::NoMemory { free_mb: 900, needs_mb: 1500 }, "Not enough memory", "900 MB free, the translator needs 1.5 GB", OnTone::Problem),
            (TranslateState::NoVrchat, "VRChat not found", "Start VRChat", OnTone::Problem),
            (TranslateState::NeedsAgreement, "Waiting for you", "Agree below", OnTone::Problem),
            (TranslateState::NeedsAddress, "No AI server address", "Settings", OnTone::Problem),
            (TranslateState::Problem { key: "The built-in translator could not be downloaded.".into(), detail: None }, "Download failed", "Check the connection", OnTone::Problem),
            (TranslateState::Problem { key: "The text reader could not be downloaded.".into(), detail: None }, "Download failed", "Off and On", OnTone::Problem),
            (TranslateState::Problem { key: "SteamVR does not show the headset's view.".into(), detail: None }, "No view to read", "restart SteamVR", OnTone::Problem),
            (TranslateState::Problem { key: "VRChat's window cannot be read here.".into(), detail: None }, "No window to read", "captured", OnTone::Problem),
            (TranslateState::Problem { key: "The AI server does not answer.".into(), detail: None }, "Stopped by a problem", "does not answer", OnTone::Problem),
        ];
        for (state, title, detail, tone) in cases {
            f.status.state = state.clone();
            let (t, d, k) = stage(&f);
            assert!(t.contains(title) && d.contains(detail) && k == tone, "{state:?}: {t:?} / {d:?} / {k:?}");
        }
        // A stage that takes long says for how long.
        f.status.state = TranslateState::LoadingTranslator;
        f.status.state_s = 5;
        assert_eq!(stage(&f).0, "Loading the translator… 5 s");
        f.status.state_s = 0;
        // Once a look was read: on, and what it found, or that nothing was found yet.
        f.status.state = TranslateState::Looking;
        f.status.looks = 4;
        assert_eq!(stage(&f), ("On: no text found yet".into(), "Look at a sign or the chat: text in view is translated.".into(), OnTone::On));
        f.status.lines = 2;
        f.status.first_line = Some("Bienvenue au club".into());
        f.status.state = TranslateState::Translating(2);
        assert_eq!(stage(&f), ("On: translating".into(), "Found “Bienvenue au club”: its translation is on its way".into(), OnTone::On));
        f.status.shown = 1;
        assert_eq!(stage(&f).1, "First found: “Bienvenue au club”");
        f.status.state = TranslateState::Paused;
        assert_eq!(stage(&f).0, "On: paused");
        // Round 10: through a pane, on and waiting for it to be held still on text.
        f.status.state = TranslateState::Aim { camera: false };
        assert_eq!((stage(&f).0, stage(&f).2), ("On: through the frame".into(), OnTone::On));
        f.status.state = TranslateState::Aim { camera: true };
        assert!(stage(&f).1.contains("VRChat's camera"));
    }

    /// Batch 1203: the model's memory line reads the process that holds it from the footprint's rows (a fake sampler here):
    /// what it holds beyond its memory before On, with its shares while it works; loading; back to "0 MB · stopped" once
    /// let go; and no memory of ours when something else translates.
    #[test]
    fn the_memory_line_follows_the_model_to_nothing() {
        use crate::state::TranslateModel;
        let sampled = |mb: f32| vec![ProcessUsage { name: "SteamVR overlay".into(), role: "overlay".into(), memory_mb: mb, cpu_percent: 0.0, part: true, gpu_percent: Some(2.0), ..Default::default() }];
        let model = |held| Some(TranslateModel { role: "overlay".into(), before_mb: Some(210.0), held });
        let mut f = TranslateFacts { enabled: true, provider: TranslateProvider::ThisComputer, ..Default::default() };
        assert_eq!(memory_line(&f), "Translation model: 0 MB · stopped", "never loaded");
        f.status.model = model(ModelHeld::Loading);
        assert_eq!(memory_line(&f), "Translation model: loading into memory", "nothing measured yet");
        f.usage = sampled(700.0);
        assert_eq!(memory_line(&f), "Translation model: loading, 490 MB in memory so far");
        f.status.model = model(ModelHeld::InMemory);
        f.usage = sampled(1172.0);
        let line = memory_line(&f);
        assert!(line.starts_with("Translation model: 962 MB in memory · CPU 0 % · GPU 2 %"), "{line}");
        assert!(line.contains("SteamVR overlay"), "says which process holds it: {line}");
        f.usage = sampled(2238.0);
        assert!(memory_line(&f).starts_with("Translation model: 2.0 GB in memory"), "a batch's scratch counts while it works");
        // Off: the model let go, the process's row going back down second by second.
        f.enabled = false;
        f.status.model = model(ModelHeld::Released);
        f.usage = sampled(600.0);
        assert_eq!(memory_line(&f), "Translation model: stopped, 390 MB still going back to the system");
        f.usage = sampled(228.0);
        assert_eq!(memory_line(&f), "Translation model: 0 MB · stopped", "within the reading runtime's 18 MB: nothing");
        f.status.model = None;
        assert_eq!(memory_line(&f), "Translation model: 0 MB · stopped");
        // Someone else translates: no memory of ours to show.
        f.enabled = true;
        f.provider = TranslateProvider::Orbiters;
        assert!(memory_line(&f).contains("Orbiters' server"));
        f.provider = TranslateProvider::ThisComputer;
        f.status.server = Some("http://127.0.0.1:1234/v1".into());
        assert!(memory_line(&f).contains("AI app"));
    }

    /// The On button and the memory line fit their places in every language.
    #[test]
    fn the_on_button_s_sheet_has_room_for_the_memory_row() {
        let facts = Facts { sheet: Some(Sheet::Translate), ..Facts::default() };
        let items = translate_items(&facts);
        let on = items.iter().find(|i| i.look == Look::TranslateOn).expect("an On button");
        assert!(on.rect.width() >= 400.0, "wide enough for a stage and what it takes");
        assert!(row(row_memory(true)) + HIGH <= row(row_notice(true)), "the memory row before the notice");
        // In a headset the Where row comes first, and the notice takes the memory row's place: the sheet keeps its height.
        assert_eq!(row_notice(false), row_memory(false));
        assert!(row(row_notice(false)) + HIGH <= 576.0 && row(row_notice(true)) + HIGH <= 576.0);
    }
}
