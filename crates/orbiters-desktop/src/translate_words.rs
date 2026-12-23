//! Live translation's facts and words, shared by the orbit menu's Translation sheet (overlay) and the Settings page's
//! card (pages): what is drawn, the On button's words and tone, the status and memory lines, the notices. Moved down from
//! `overlay/orbit/panels/translate_sheet.rs`, which re-exports it, so the page no longer reaches into the overlay (layers).

use crate::state::{ModelHeld, ProcessUsage, TranslateState, TranslateStatus};
use orbiters_core::settings::{TranslateProvider, TranslateShow};
use orbiters_i18n::{mark, tr, tr_ctx};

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

/// A file of that name in the app's logs folder asks the overlay for a recording of how translations follow the world (the
/// Settings card's "Record two minutes" writes it; `overlay::translate` records and removes it). Here so the page does not
/// reach into the overlay (layers).
pub const RECORD_FLAG: &str = "translation-record.on";

/// The languages one can translate into: the app's own, then others common around VRChat. Each in its own name.
pub const TARGETS: [(&str, &str); 11] = [("en", "English"), ("fr", "Français"), ("ja", "日本語"), ("es", "Español"), ("pt-BR", "Português (Brasil)"), ("de", "Deutsch"), ("ko", "한국어"), ("zh-Hans", "简体中文"), ("pl", "Polski"), ("ru", "Русский"), ("it", "Italiano")]; // i18n: not shown (languages in their own names)

/// The language after (or before) `now` in [`TARGETS`].
pub fn target_after(now: &str, after: bool) -> &'static str {
    let at = TARGETS.iter().position(|(t, _)| t.eq_ignore_ascii_case(now)).unwrap_or(0);
    let n = TARGETS.len();
    TARGETS[if after { (at + 1) % n } else { (at + n - 1) % n }].0
}

pub fn target_name(tag: &str) -> &'static str {
    TARGETS.iter().find(|(t, _)| t.eq_ignore_ascii_case(tag)).map_or(TARGETS[0].1, |(_, n)| n)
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
        TranslateState::Aim { camera: false } => on(mark("On: on the held screen"), Some(tr("Aim the screen at some text and hold it still.").to_string())),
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
                let why = if cfg!(target_os = "macos") { tr("macOS gives no picture of VRChat's window: see Orbiters' Settings, Translation.") } else { tr("Windows does not let VRChat's window be captured here.") };
                problem(mark("No window to read"), why.to_string())
            } else {
                problem(mark("Stopped by a problem"), tr(k).to_string())
            }
        }
    }
}

/// The problem VRChat's camera has when it sends no picture to read (its Spout stream off): the reader's [`TranslateState::Problem`] key.
pub const NO_CAMERA_PICTURE: &str = mark("VRChat's camera sends no picture to read");

/// What the tile says to do when VRChat's camera sends no picture (batch 1206, Enzo: "it seems to get stuck asking me to change the camera
/// mode, even if it could do it itself"): Orbiters switches the camera to Stream with Spout Stream on over OSC by itself, so only what
/// cannot be set from outside is asked: VRChat's OSC switch when VRChat has said nothing over OSC (`camera_open`: what VRChat said of its
/// camera, none when it never spoke), else the camera's own two settings, should the switch not have taken.
pub fn no_camera_picture_detail(camera_open: Option<bool>) -> &'static str {
    match camera_open {
        None => mark("Orbiters switches the camera to Stream by itself, over OSC, and VRChat's OSC is off: turn it on in VRChat's Action Menu, Options, OSC, Enabled."),
        Some(_) => mark("Orbiters switched the camera to Stream with Spout Stream on, and still no picture came: in the camera's settings, check that Stream is chosen and Spout Stream is on."),
    }
}

/// A status saying VRChat's camera sends no picture gets [`no_camera_picture_detail`] as what to do.
pub fn camera_problem_said(status: &mut TranslateStatus, camera_open: Option<bool>) {
    if let TranslateState::Problem { key, detail } = &mut status.state {
        if key == NO_CAMERA_PICTURE {
            *detail = Some(no_camera_picture_detail(camera_open).to_string());
        }
    }
}

/// The Translate tile by VRChat's camera (batch 1205, Enzo: it turned to Stop, the card under the camera said "Hold VRChat's camera still
/// on the text", and nothing was ever translated): what it does as it happens. A word on the tile, the On button's stages in full on the
/// card under the camera, and a real problem when it cannot work.
#[derive(Clone, Debug, PartialEq)]
pub struct CameraTile {
    /// On the tile (it stays the button that stops it).
    pub word: String,
    /// On the card under the camera: none while it is off.
    pub card: Option<(String, String)>,
    pub tone: OnTone,
}

/// The camera's Translate tile now.
pub fn camera_tile(f: &TranslateFacts) -> CameraTile {
    if !f.camera {
        return CameraTile { word: tr_ctx("translate what the camera shows", "Translate").to_string(), card: None, tone: OnTone::Off };
    }
    let s = &f.status;
    // The page's On button's stages, for the camera alone too.
    let b = on_button(&TranslateFacts { enabled: true, ..f.clone() });
    let full = |b: &OnButton| (b.title.clone(), b.detail.clone().unwrap_or_default());
    let stop = || tr_ctx("stop translating what the camera shows", "Stop").to_string();
    let (word, card, tone) = match &s.state {
        TranslateState::Off | TranslateState::Starting => (tr("Starting…").to_string(), full(&b), OnTone::Busy),
        TranslateState::Downloading { done, total } | TranslateState::DownloadingTranslator { done, total } => (format!("{} %", percent(*done, *total)), full(&b), OnTone::Busy),
        TranslateState::LoadingTranslator => (tr_ctx("the camera's Translate tile", "Loading…").to_string(), full(&b), OnTone::Busy),
        TranslateState::Waking => (tr_ctx("the camera's Translate tile", "Waking…").to_string(), full(&b), OnTone::Busy),
        TranslateState::Aim { .. } => (
            tr_ctx("the camera's Translate tile", "Hold still").to_string(),
            (tr("Hold the camera still a moment").to_string(), tr("Its picture is read once it stops moving: the translations show on it then.").to_string()),
            OnTone::Busy,
        ),
        TranslateState::Looking if s.looks == 0 => (
            tr_ctx("the camera's Translate tile", "Reading…").to_string(),
            (tr("Reading the camera's picture…").to_string(), orbiters_i18n::tr!("A first look: about {seconds} s, longer with much text in view", seconds = USUAL_LOOK_S)),
            OnTone::Busy,
        ),
        TranslateState::Looking | TranslateState::Translating(_) if s.shown == 0 && s.lines == 0 => (
            tr_ctx("the camera's Translate tile", "No text").to_string(),
            (tr("No text in the camera's picture").to_string(), tr("Point the camera at a sign or the chat.").to_string()),
            OnTone::On,
        ),
        TranslateState::Looking | TranslateState::Translating(_) if s.shown == 0 => {
            let detail = match &s.first_line {
                Some(line) => orbiters_i18n::tr!("Found “{line}”: its translation is on its way", line = line),
                None => orbiters_i18n::tr_n("Translating {count} line…", "Translating {count} lines…", s.lines.max(1) as u64),
            };
            (tr_ctx("the camera's Translate tile", "Translating…").to_string(), (tr("Translating what the camera shows").to_string(), detail), OnTone::Busy)
        }
        TranslateState::Looking | TranslateState::Translating(_) => (
            stop(),
            (orbiters_i18n::tr_n("{count} translation on the camera", "{count} translations on the camera", s.shown as u64), tr("Move the camera and they follow its picture. Stop ends it.").to_string()),
            OnTone::On,
        ),
        TranslateState::Paused => (stop(), (tr("On: paused").to_string(), tr("While a menu covers the view.").to_string()), OnTone::On),
        TranslateState::Problem { key, detail } if key == NO_CAMERA_PICTURE => (
            tr_ctx("the camera's Translate tile", "No picture").to_string(),
            (tr(NO_CAMERA_PICTURE).to_string(), detail.as_deref().map(tr).unwrap_or_default().to_string()),
            OnTone::Problem,
        ),
        TranslateState::Problem { .. } | TranslateState::NeedsAgreement | TranslateState::NeedsAddress | TranslateState::NoLocalTranslator | TranslateState::NoMemory { .. } | TranslateState::NoVrchat => {
            (tr_ctx("the camera's Translate tile", "Problem").to_string(), full(&b), OnTone::Problem)
        }
    };
    CameraTile { word, card: Some(card), tone }
}

/// What the held translation screen's strip says (batch 1205): what it does now, in the On button's stages, and what to do. `shown`: the
/// translations on the picture it shows (none: it is glass, aimed); `hold`: its picture is held; `moving`: a hand carries it (batch 1206:
/// what it showed is blurred, and read again where it is let go).
pub fn screen_words(s: &TranslateStatus, shown: Option<u32>, hold: bool, moving: bool) -> (String, OnTone) {
    let f = TranslateFacts { enabled: true, status: s.clone(), ..Default::default() };
    let b = on_button(&f);
    match (&s.state, shown) {
        (TranslateState::Off | TranslateState::Starting | TranslateState::Downloading { .. } | TranslateState::DownloadingTranslator { .. } | TranslateState::LoadingTranslator | TranslateState::Waking, _) => (b.title, OnTone::Busy),
        (TranslateState::Problem { .. } | TranslateState::NeedsAgreement | TranslateState::NeedsAddress | TranslateState::NoLocalTranslator | TranslateState::NoMemory { .. } | TranslateState::NoVrchat, _) => {
            (b.detail.map_or(b.title.clone(), |d| format!("{} · {d}", b.title)), OnTone::Problem)
        }
        (TranslateState::Paused, _) => (tr("Paused while a menu is open.").to_string(), OnTone::On),
        _ if moving => (tr("Let go of it on some text: it reads there").to_string(), OnTone::Busy),
        (TranslateState::Translating(n), Some(0)) => (orbiters_i18n::tr_n("Translating {count} line…", "Translating {count} lines…", (*n).max(1) as u64), OnTone::Busy),
        (_, Some(0)) => (tr("Translating…").to_string(), OnTone::Busy),
        (_, Some(n)) if hold => (orbiters_i18n::tr_n("Held · {count} translation", "Held · {count} translations", n as u64), OnTone::On),
        (_, Some(n)) => (orbiters_i18n::tr_n("{count} translation · press the screen to read again", "{count} translations · press the screen to read again", n as u64), OnTone::On),
        (TranslateState::Aim { .. }, None) => (tr("Hold the screen still on some text").to_string(), OnTone::Busy),
        (TranslateState::Looking | TranslateState::Translating(_), None) if s.looks > 0 && s.lines == 0 => (tr("No text here: aim it at a sign or the chat").to_string(), OnTone::On),
        (TranslateState::Looking | TranslateState::Translating(_), None) => (tr("Reading…").to_string(), OnTone::Busy),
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
            let cores = crate::perf::cores();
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
        TranslateState::Aim { camera: false } => tr("Aim the screen at some text and hold it still.").to_string(),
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
        WorldFollow::NoAnchor => tr("World following: no N4N0 anchor on this avatar, so translations follow your sticks only and drift as you move. Add N4N0 to the avatar with Toolkit to keep them in place."),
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

#[cfg(test)]
mod tests {
    use super::*;

    fn camera(state: TranslateState) -> TranslateFacts {
        TranslateFacts { enabled: false, camera: true, status: TranslateStatus { state, ..Default::default() }, ..Default::default() }
    }

    /// Batch 1205: the camera's Translate tile went to Stop at once and the card asked to hold the camera still while nothing ever came.
    /// Now it goes through the On button's stages (starting, downloading, loading, reading, translating or no text found) and says a real
    /// problem when VRChat's camera sends no picture; Translation itself off (the camera alone) changes nothing of that.
    #[test]
    fn the_camera_tile_says_each_stage_and_a_real_problem() {
        let off = TranslateFacts { camera: false, ..camera(TranslateState::Off) };
        assert_eq!(camera_tile(&off), CameraTile { word: tr_ctx("translate what the camera shows", "Translate").to_string(), card: None, tone: OnTone::Off });
        let stage = |state: TranslateState| camera_tile(&camera(state));
        let pressed = stage(TranslateState::Off);
        assert_eq!((pressed.word.as_str(), pressed.tone), (tr("Starting…"), OnTone::Busy), "pressed: starting, not Stop");
        assert_eq!(stage(TranslateState::Downloading { done: 1, total: 4 }).word, "25 %");
        assert_eq!(stage(TranslateState::LoadingTranslator).tone, OnTone::Busy);
        let reading = stage(TranslateState::Looking);
        assert_eq!((reading.word.as_str(), reading.tone), (tr_ctx("the camera's Translate tile", "Reading…"), OnTone::Busy), "no look yet");
        let mut none = camera(TranslateState::Looking);
        none.status.looks = 3;
        let none = camera_tile(&none);
        assert_eq!((none.word.as_str(), none.tone), (tr_ctx("the camera's Translate tile", "No text"), OnTone::On));
        let mut found = camera(TranslateState::Translating(2));
        (found.status.looks, found.status.lines) = (1, 2);
        assert_eq!(camera_tile(&found).word, tr_ctx("the camera's Translate tile", "Translating…"));
        found.status.shown = 2;
        let on = camera_tile(&found);
        assert_eq!((on.word.as_str(), on.tone), (tr_ctx("stop translating what the camera shows", "Stop"), OnTone::On), "translations on the camera: Stop");
        let dark = stage(TranslateState::Problem { key: NO_CAMERA_PICTURE.into(), detail: Some("Choose Stream".into()) });
        assert_eq!(dark.tone, OnTone::Problem);
        assert_eq!(dark.card, Some((tr(NO_CAMERA_PICTURE).to_string(), "Choose Stream".to_string())));
        assert_eq!(stage(TranslateState::NoLocalTranslator).tone, OnTone::Problem);
        assert_eq!(stage(TranslateState::Aim { camera: true }).word, tr_ctx("the camera's Translate tile", "Hold still"), "moving: it says so, and reads once still");
    }

    /// The held screen's strip: glass says what to do, a picture says what is on it, a problem says what is wrong.
    #[test]
    fn the_screen_says_what_it_does() {
        let status = |state: TranslateState, looks: u32, lines: u32| TranslateStatus { state, looks, lines, ..Default::default() };
        assert_eq!(screen_words(&status(TranslateState::Aim { camera: false }, 0, 0), None, false, false).1, OnTone::Busy);
        assert_eq!(screen_words(&status(TranslateState::Looking, 2, 0), None, false, false), (tr("No text here: aim it at a sign or the chat").to_string(), OnTone::On));
        assert_eq!(screen_words(&status(TranslateState::Translating(3), 1, 3), Some(0), false, false).1, OnTone::Busy);
        assert_eq!(screen_words(&status(TranslateState::Looking, 1, 3), Some(3), false, false).1, OnTone::On);
        assert!(screen_words(&status(TranslateState::Looking, 1, 3), Some(3), true, false).0.contains('3'));
        assert_eq!(screen_words(&status(TranslateState::NoLocalTranslator, 0, 0), None, false, false).1, OnTone::Problem);
        // Batch 1206: carried, it says what happens when it is let go.
        assert_eq!(screen_words(&status(TranslateState::Looking, 1, 3), None, false, true).0, tr("Let go of it on some text: it reads there"));
    }

    /// Batch 1206, Enzo: "it seems to get stuck asking me to change the camera mode, even if it could do it itself". The camera's "No picture"
    /// never asks to choose Stream first: Orbiters switches it over OSC, so it asks for VRChat's OSC switch when VRChat never spoke over OSC,
    /// and only otherwise for the camera's own two settings. Another problem keeps its words.
    #[test]
    fn no_picture_asks_only_what_orbiters_cannot_set() {
        let problem = |key: &str| TranslateStatus { state: TranslateState::Problem { key: key.into(), detail: Some("Choose Stream".into()) }, ..Default::default() };
        let detail = |s: &TranslateStatus| match &s.state {
            TranslateState::Problem { detail, .. } => detail.clone().unwrap_or_default(),
            _ => String::new(),
        };
        let mut silent = problem(NO_CAMERA_PICTURE);
        camera_problem_said(&mut silent, None);
        assert!(detail(&silent).contains("OSC") && detail(&silent).contains("Enabled"), "{}", detail(&silent));
        let mut heard = problem(NO_CAMERA_PICTURE);
        camera_problem_said(&mut heard, Some(true));
        assert_eq!(detail(&heard), no_camera_picture_detail(Some(true)));
        assert!(detail(&heard).starts_with("Orbiters switched"), "it says what it did itself");
        let mut other = problem("The text reader could not start.");
        camera_problem_said(&mut other, None);
        assert_eq!(detail(&other), "Choose Stream");
        // The tile's card says it in the person's words.
        let tile = camera_tile(&TranslateFacts { camera: true, status: heard, ..Default::default() });
        assert_eq!(tile.card.map(|c| c.1), Some(tr(no_camera_picture_detail(Some(true))).to_string()));
    }
}
