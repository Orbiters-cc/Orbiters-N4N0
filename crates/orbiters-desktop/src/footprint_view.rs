//! What Orbiters - N4N0 takes of this computer, in words (batch 1201 C round 5, Enzo: "it would be nice if it could give more
//! numbers like how much CPU, GPU and RAM it takes"): the same rows for the window's Footprint card and the overlay's sheet.
//! Each of Orbiters' processes with its memory (Task Manager's), its processor share (of the whole computer, and in cores),
//! and, while a panel shows, its share of the graphics card and its memory there; VRChat beside them for scale; the whole
//! computer above. The voice worker's row says when it holds the speech models (the usual reason for a big one).
//!
//! A panel that shows these calls [`watch`] every frame: the service measures the graphics card and the whole computer only
//! while such asks keep coming (every two seconds), never from here.

use crate::backend::Ctl;
use crate::state::Snapshot;
use orbiters_i18n::{mark, tr};

/// A row as it shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub name: String,
    /// What it holds that explains its size ("speech models loaded").
    pub note: Option<String>,
    /// What the note names, switched off in one press beside it ([`TurnOff`]; batch 1213).
    pub off: Option<TurnOff>,
    /// A process of the row above's program.
    pub part: bool,
    pub ram: String,
    pub cpu: String,
    #[cfg(target_os = "macos")]
    pub threads: String,
    pub gpu: String,
    pub vram: String,
    /// Shared GPU memory.
    pub shared: String,
}

/// The two models that turn 400 MB into 1-3 GB (batch 1202's footprint report), said from what is measured: the voice
/// worker holding about 700 MB is its speech model; the SteamVR overlay or the panels beside VRChat's menus holding over
/// 600 MB while live translation runs on this computer is the translation model (956 MB). When the speech model is let go
/// (five idle minutes, `orbiters-voice`) is the worker's own: it does not say, so no countdown is shown.
pub const SPEECH_LOADED: &str = mark("speech model in memory (it is let go after five idle minutes)");
pub const SPEECH_FOR_FLOWS: &str = mark("speech model in memory: an automation listens for what you say");
pub const SPEECH_UNLOADED: &str = mark("speech model not loaded: it loads for the next sentence");
pub const SPEECH_DOWNLOADING: &str = mark("downloading the speech models");
pub const TRANSLATION_LOADED: &str = mark("live translation: its model is in memory");
pub const TRANSLATION_ON: &str = mark("live translation on");
/// What a process holds when its model is in it, MB, for a reader that has not said where its model is (batch 1230: the
/// model read in parts holds about 460 MB, its process about 520).
const TRANSLATION_MODEL_MB: f32 = 400.0;

/// What a row's note names, and its "Turn off" beside it switches off in one press (batch 1213, Enzo: "add buttons to disable
/// translation or text recognition in one click when they are activated"): every note says what holds the row's memory or
/// processor, and each has its button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TurnOff {
    /// Live translation (the world's, the desktop's and VRChat's camera's Translate): its reader and its model go.
    Translation,
    /// N4N0's ears, the speech recognition of the AI assistant: the worker ends and its memory goes back.
    Speech,
    /// The speech models' download, a worker of its own that the assistant's Off does not end: cancelled.
    SpeechDownload,
}

/// The button's word for it.
pub const TURN_OFF: &str = mark("Turn off");
pub const CANCEL_DOWNLOAD: &str = mark("Cancel");

impl TurnOff {
    pub fn label(self) -> &'static str {
        tr(match self {
            Self::SpeechDownload => CANCEL_DOWNLOAD,
            Self::Translation | Self::Speech => TURN_OFF,
        })
    }

    /// What its press changes in the settings (none for the download: a command, [`Self::command`]). All of translation goes:
    /// the world's, the desktop's own (`window_on`) and the camera's Translate, so no reader stays to hold the model.
    pub fn patch(self) -> Option<serde_json::Value> {
        match self {
            Self::Translation => Some(serde_json::json!({ "translate": { "enabled": false, "window_on": false, "camera": false } })),
            Self::Speech => Some(serde_json::json!({ "n4n0": { "assistant": false } })),
            Self::SpeechDownload => None,
        }
    }

    /// The same on a settings draft (the window's Settings page saves its draft).
    pub fn apply(self, settings: &mut orbiters_core::settings::Settings) {
        match self {
            Self::Translation => {
                settings.translate.enabled = false;
                settings.translate.window_on = false;
                settings.translate.camera = false;
            }
            Self::Speech => settings.n4n0.assistant = false,
            Self::SpeechDownload => {}
        }
    }

    /// The command its press sends, when it is one.
    pub fn command(self) -> Option<crate::ipc::N4n0Command> {
        (self == Self::SpeechDownload).then_some(crate::ipc::N4n0Command::CancelVoiceInstall)
    }

    /// What a caption says it does.
    pub fn says(self) -> &'static str {
        tr(match self {
            Self::Translation => mark("Turns live translation off: its reader stops and its model leaves memory."),
            Self::Speech => mark("Turns the AI assistant's speech recognition off: N4N0's ears end and their memory goes back."),
            Self::SpeechDownload => mark("Cancels the speech models' download."),
        })
    }
}

/// What a row holds that explains its size, when it can be said, and what switches it off.
fn note_of(p: &orbiters_n4n0::status::ProcessUsage, snap: &Snapshot) -> Option<(String, Option<TurnOff>)> {
    let t = &snap.settings.translate;
    let assistant = snap.settings.n4n0.enabled && snap.settings.n4n0.assistant;
    match p.role.as_str() {
        // The worker's own word (batch 1208), not its size: a recogniser on its way is not loaded yet.
        "voice worker" if snap.n4n0.voice.downloading.is_some() => Some((tr(SPEECH_DOWNLOADING).to_string(), Some(TurnOff::SpeechDownload))), // i18n: not shown (a process's role)
        // (Off a moment ago, the worker still ending: nothing left to turn off, no button.)
        "voice worker" if snap.n4n0.voice.recognizer_loaded && snap.n4n0.voice.phrases => Some((tr(SPEECH_FOR_FLOWS).to_string(), None)), // i18n: not shown (a process's role)
        "voice worker" if snap.n4n0.voice.recognizer_loaded => Some((tr(SPEECH_LOADED).to_string(), assistant.then_some(TurnOff::Speech))), // i18n: not shown (a process's role)
        "voice worker" if snap.n4n0.voice.running => Some((tr(SPEECH_UNLOADED).to_string(), assistant.then_some(TurnOff::Speech))), // i18n: not shown (a process's role)
        // VRChat's camera's Translate reads in the SteamVR overlay with the switch itself off.
        "overlay" | "orbit-desktop" if t.enabled || (t.camera && p.role == "overlay") => { // i18n: not shown (processes' roles)
            let local = t.provider == orbiters_core::settings::TranslateProvider::ThisComputer;
            // The reader's own word when it is this row's (batch 1230), its size otherwise.
            let loaded = match snap.translate.model.as_ref().filter(|m| m.role == p.role) {
                Some(m) => m.held == crate::state::ModelHeld::InMemory,
                None => p.memory_mb >= TRANSLATION_MODEL_MB,
            };
            Some((tr(if local && loaded { TRANSLATION_LOADED } else { TRANSLATION_ON }).to_string(), Some(TurnOff::Translation)))
        }
        _ => None,
    }
}
/// What a cell says when that number cannot be given.
pub const NONE: &str = "—";

/// What stays of live translation in a process after Off (batch 1208, measured on a release build with
/// `examples/translate_start --parallel --cycles 3`: 44 MB before On, 2.2 GB translating, 62-65 MB after each Off): ONNX Runtime's
/// library and what it sets up once, which a process cannot unload; the rest goes back at once.
pub const TRANSLATION_KEPT_MB: f32 = 20.0;
/// The speech recogniser loaded in N4N0's ears (batch 1208, the release `orbiters-voice` measured: 28 MB with its VAD only, 700 MB
/// with the recogniser, nothing once it ends).
pub const SPEECH_LOADED_MB: f32 = 700.0;

/// What the Translation switch beside the footprint says (batch 1208): what translation holds now, and what Off gives back.
pub fn translation_switch(snap: &Snapshot) -> String {
    let t = &snap.settings.translate;
    let facts = crate::translate_words::TranslateFacts {
        enabled: t.on_here(),
        provider: t.provider,
        target: t.target.clone().unwrap_or_else(|| orbiters_i18n::language().plain().tag().to_string()),
        keep_english: t.keep_english,
        agreed: if orbiters_core::here::HERE.eye_picture { t.orbiters_agreed } else { t.orbiters_agreed_window },
        show: t.show,
        camera: t.camera,
        status: (*snap.translate).clone(),
        usage: (*snap.n4n0.resources).clone(),
    };
    let line = crate::translate_words::memory_line(&facts);
    // The memory line, a sentence of its own (some of its texts end with their full stop, some do not).
    let ended = if line.ends_with(['.', '。']) { line.clone() } else { format!("{line}.") };
    let held = facts.status.model.as_ref().map(|m| m.held);
    if t.on_here() {
        // Turned on again while the last reader finishes: it goes first, one model in memory at a time.
        if facts.status.ending {
            return tr(mark("Starting once the last reader has finished and let its model go: one model in memory at a time.")).to_string();
        }
        // Something of it in this computer's memory (its model loading or loaded here): Off lets it go. Stopped, or
        // translated elsewhere, the line says there is nothing to give back.
        let holds = t.provider == orbiters_core::settings::TranslateProvider::ThisComputer
            && facts.status.server.is_none()
            && held.is_some_and(|h| h != crate::state::ModelHeld::Released);
        return if holds { format!("{ended} {}", tr(mark("Off lets it go."))) } else { ended };
    }
    // Off, the reader still in its look or its model not let go yet (Off only asks it to stop): not done, and said so until
    // the reader says it let the model go (batch 1208).
    if facts.status.ending || held.is_some_and(|h| h != crate::state::ModelHeld::Released) {
        return tr(mark("Stopping: the reader finishes what it is doing, then lets the translation model go.")).to_string();
    }
    // Let go, and still going back to the system: said as measured.
    let going = held == Some(crate::state::ModelHeld::Released) && line != tr(mark("Translation model: 0 MB · stopped"));
    if going {
        return ended;
    }
    orbiters_i18n::tr!(
        "Off: nothing of it runs. A program that ran it keeps about {size} until it restarts: ONNX Runtime, which a program loads only once.",
        size = mb(TRANSLATION_KEPT_MB)
    )
}

/// What the AI assistant's switch beside the footprint says (batch 1208): what its speech recognition, N4N0's ears (a
/// program of its own), holds now; Off ends that program, so all of it goes back.
pub fn speech_switch(snap: &Snapshot) -> String {
    let n = &snap.settings.n4n0;
    let voice = &snap.n4n0.voice;
    let on = n.enabled && n.assistant;
    // The speech models' download is a worker of its own, which Off does not end: it goes on until it ends or is cancelled.
    if let Some(done) = voice.downloading {
        let percent = format!("{:.0}", done.clamp(0.0, 1.0) * 100.0);
        return if on {
            orbiters_i18n::tr!("Downloading the speech models: {percent} %. N4N0's ears start once they are here.", percent = percent)
        } else {
            orbiters_i18n::tr!("Speech recognition is off. The speech models' download goes on ({percent} %) until it ends or you cancel it.", percent = percent)
        };
    }
    let ears = snap.n4n0.resources.iter().find(|r| r.role == "voice worker"); // i18n: not shown (a process's role)
    match ears {
        // Turned off a moment ago: the worker is being ended.
        Some(_) if !on => tr(mark("Stopping N4N0's ears: their memory goes back as they end.")).to_string(),
        // Loaded as the worker said, its size measured.
        Some(r) if voice.recognizer_loaded => orbiters_i18n::tr!("Its speech recognition, N4N0's ears, holds {size} with the speech recogniser loaded. Off ends it and gives all of it back.", size = mb(r.memory_mb)),
        Some(r) => orbiters_i18n::tr!("Its speech recognition, N4N0's ears, holds {size}; the speech recogniser (about {model}) loads for the next sentence. Off ends it.", size = mb(r.memory_mb), model = mb(SPEECH_LOADED_MB)),
        None if on => orbiters_i18n::tr!("Its speech recognition, N4N0's ears, runs while VRChat does: about {model} once the speech recogniser loads. Off, none of it runs.", model = mb(SPEECH_LOADED_MB)),
        None => tr(mark("Off: no speech recognition runs and none of it is in memory. Nothing is transcribed and nothing goes to Orbiters.")).to_string(),
    }
}

/// Memory in words: "179 MB", "1.0 GB".
pub fn mb(mb: f32) -> String {
    if mb >= 1000.0 {
        orbiters_ui::format::sized(f64::from(mb) / 1024.0, 1, 3)
    } else {
        orbiters_ui::format::sized(f64::from(mb).max(0.0), 0, 2)
    }
}

/// A processor share (`percent` of one core) in words: of the whole computer, and in cores.
pub fn cpu(percent: f32, cores: f32) -> String {
    let whole = percent / cores.max(1.0);
    let used = percent / 100.0;
    let used = if used > 0.0 && used < 0.05 { "<0.1".to_string() } else { format!("{used:.1}") };
    orbiters_i18n::tr!("{percent} % · {cores} cores", percent = format!("{whole:.0}"), cores = used)
}

/// The rows of `snap`'s footprint.
pub fn rows(snap: &Snapshot) -> Vec<Row> {
    let n = crate::perf::cores();
    snap.n4n0
        .resources
        .iter()
        .map(|p| {
            let (note, off) = note_of(p, snap).map_or((None, None), |(note, off)| (Some(note), off));
            Row {
            name: p.name.clone(),
            note,
            off,
            part: p.part,
            ram: mb(p.memory_mb),
            cpu: cpu(p.cpu_percent, n),
            #[cfg(target_os = "macos")]
            threads: if p.threads == 0 { NONE.to_string() } else { p.threads.to_string() },
            gpu: p.gpu_percent.map_or_else(|| NONE.to_string(), |g| format!("{g:.0} %")),
            vram: p.gpu_mb.map_or_else(|| NONE.to_string(), mb),
            shared: p.gpu_shared_mb.map_or_else(|| NONE.to_string(), mb),
            }
        })
        .collect()
}

/// Keep the same columns on the window card and the panel beside the game.
#[cfg(target_os = "macos")]
pub const COLUMNS: usize = 3;
#[cfg(not(target_os = "macos"))]
pub const COLUMNS: usize = 5;

pub fn headings() -> [&'static str; COLUMNS] {
    #[cfg(target_os = "macos")]
    return [tr("RAM"), tr("CPU"), tr("Threads")];
    #[cfg(not(target_os = "macos"))]
    [tr("RAM"), tr("CPU"), tr("GPU"), tr("GPU memory"), orbiters_i18n::tr_ctx("gpu memory", "Shared")]
}

impl Row {
    pub fn values(&self) -> [&str; COLUMNS] {
        #[cfg(target_os = "macos")]
        return [&self.ram, &self.cpu, &self.threads];
        #[cfg(not(target_os = "macos"))]
        [&self.ram, &self.cpu, &self.gpu, &self.vram, &self.shared]
    }
}

pub fn memory_note() -> &'static str {
    if cfg!(target_os = "macos") {
        tr("Memory as Activity Monitor counts it, including compressed memory.")
    } else {
        tr("Memory as Task Manager counts it: what each process takes for itself.")
    }
}

/// The whole computer in one line, while it is measured.
pub fn machine(snap: &Snapshot) -> Option<String> {
    let m = &snap.footprint;
    if !m.watched {
        return None;
    }
    let mut parts = Vec::new();
    if let Some(c) = m.cpu_percent {
        parts.push(orbiters_i18n::tr!("CPU {percent} % of {cores} cores", percent = format!("{c:.0}"), cores = m.cores));
    }
    if let (Some(used), Some(total)) = (m.memory_used_mb, m.memory_total_mb) {
        parts.push(orbiters_i18n::tr!("RAM {used} of {total}", used = mb(used), total = mb(total)));
    }
    if let Some(g) = m.gpu_percent {
        parts.push(orbiters_i18n::tr!("GPU {percent} %", percent = format!("{g:.0}")));
    }
    if let Some(v) = m.vram_used_mb {
        parts.push(orbiters_i18n::tr!("GPU memory {used}", used = mb(v)));
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// Why the GPU columns are empty, when they are.
pub fn gpu_note(snap: &Snapshot) -> Option<&'static str> {
    if cfg!(target_os = "macos") {
        return None;
    }
    let m = &snap.footprint;
    if m.gpu_unavailable {
        Some(tr(if cfg!(windows) { mark("Windows' graphics counters do not answer here: no GPU figures.") } else { mark("GPU figures are given on Windows only.") }))
    } else if !m.watched || snap.n4n0.resources.iter().all(|r| r.gpu_percent.is_none()) {
        Some(tr(mark("Measuring the graphics card…")))
    } else if snap.n4n0.resources.iter().any(|r| r.gpu_percent.is_some() && r.gpu_mb.is_none()) {
        Some(tr(mark("“—”: this graphics memory could not be measured.")))
    } else {
        None
    }
}

/// A panel showing these asks for them, at most every two seconds (`id`: where the last ask is kept).
pub fn watch(ctx: &egui::Context, ctl: &Ctl) {
    if !crate::win_cover::is_shown(ctx) {
        return;
    }
    let id = egui::Id::new("footprint-watch-asked");
    let now = ctx.input(|i| i.time);
    let last = ctx.data(|d| d.get_temp::<f64>(id));
    if last.is_none_or(|t| now - t >= 2.0 || now < t) {
        ctx.data_mut(|d| d.insert_temp(id, now));
        ctl.watch_footprint();
    }
    ctx.request_repaint_after(std::time::Duration::from_secs(2));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_numbers_read_as_task_manager_s() {
        assert_eq!(mb(179.4), "179 MB");
        assert_eq!(mb(1024.0), "1.0 GB");
        assert_eq!(cpu(50.0, 16.0), "3 % · 0.5 cores");
        assert_eq!(cpu(1.0, 16.0), "0 % · <0.1 cores");
        assert_eq!(cpu(0.0, 8.0), "0 % · 0.0 cores");
    }

    /// The voice worker's row says it holds the speech models while it runs; GPU cells stay empty until measured.
    #[test]
    fn the_rows_say_what_explains_a_big_one() {
        use orbiters_n4n0::status::ProcessUsage;
        let mut snap = Snapshot::new(Default::default());
        *snap.n4n0.resources = vec![
            ProcessUsage { name: "Orbiters - N4N0".into(), memory_mb: 1200.0, cpu_percent: 2.0, role: "orbiters".into(), ..Default::default() },
            ProcessUsage { name: "N4N0's ears".into(), memory_mb: 1030.0, part: true, role: "voice worker".into(), gpu_percent: Some(1.0), gpu_mb: Some(12.0), ..Default::default() },
        ];
        snap.n4n0.voice.running = true;
        // Loaded as the worker said (batch 1208), not guessed from its size.
        snap.n4n0.voice.recognizer_loaded = true;
        let rows = rows(&snap);
        assert_eq!(rows[0].note, None);
        assert_eq!(rows[0].gpu, NONE);
        assert_eq!(rows[1].note.as_deref(), Some("speech model in memory (it is let go after five idle minutes)"));
        assert_eq!((rows[1].ram.as_str(), rows[1].gpu.as_str(), rows[1].vram.as_str()), ("1.0 GB", "1 %", "12 MB"));
        assert_eq!(machine(&snap), None);
        snap.footprint = crate::parts::footprint::Machine { cores: 16, cpu_percent: Some(23.0), memory_total_mb: Some(32_768.0), memory_used_mb: Some(18_432.0), gpu_percent: Some(61.0), vram_used_mb: Some(9000.0), watched: true, gpu_unavailable: false, ..Default::default() };
        assert_eq!(machine(&snap).as_deref(), Some("CPU 23 % of 16 cores · RAM 18.0 GB of 32.0 GB · GPU 61 % · GPU memory 8.8 GB"));
    }

    /// Round 7: the voice worker's row says whether its speech model is in memory, from what it holds; the overlay's row says
    /// live translation, and its model only when it runs on this computer and the process holds it.
    #[test]
    fn the_two_models_are_named_from_what_is_measured() {
        use orbiters_n4n0::status::ProcessUsage;
        let mut snap = Snapshot::new(Default::default());
        let row = |role: &str, memory_mb: f32| ProcessUsage { name: role.into(), memory_mb, part: true, role: role.into(), ..Default::default() };
        *snap.n4n0.resources = vec![row("voice worker", 720.0), row("overlay", 1400.0), row("orbit-desktop", 200.0), row("window", 900.0)];
        snap.n4n0.voice.recognizer_loaded = true;
        let notes = |snap: &Snapshot| rows(snap).into_iter().map(|r| r.note).collect::<Vec<_>>();
        assert_eq!(notes(&snap), [Some("speech model in memory (it is let go after five idle minutes)".to_string()), None, None, None], "translation off");
        snap.settings.translate.turn(true);
        snap.settings.translate.provider = orbiters_core::settings::TranslateProvider::ThisComputer;
        assert_eq!(notes(&snap)[1..], [Some("live translation: its model is in memory".to_string()), Some("live translation on".into()), None]);
        // Batch 1230: the model read in parts, its process about 520 MB, named from the reader's own word.
        *snap.n4n0.resources = vec![row("voice worker", 720.0), row("overlay", 520.0), row("orbit-desktop", 200.0), row("window", 900.0)];
        let model = |held| Some(crate::state::TranslateModel { role: "overlay".into(), before_mb: Some(60.0), held });
        snap.translate.set(crate::state::TranslateStatus { model: model(crate::state::ModelHeld::InMemory), ..Default::default() });
        assert_eq!(notes(&snap)[1].as_deref(), Some("live translation: its model is in memory"));
        snap.translate.set(crate::state::TranslateStatus { model: model(crate::state::ModelHeld::Loading), ..Default::default() });
        assert_eq!(notes(&snap)[1].as_deref(), Some("live translation on"), "still loading: not in memory yet");
        snap.translate.set(Default::default());
        assert_eq!(notes(&snap)[1].as_deref(), Some("live translation: its model is in memory"), "no word from the reader: its size");
        *snap.n4n0.resources = vec![row("voice worker", 720.0), row("overlay", 1400.0), row("orbit-desktop", 200.0), row("window", 900.0)];
        snap.settings.translate.provider = orbiters_core::settings::TranslateProvider::Orbiters;
        assert_eq!(notes(&snap)[1].as_deref(), Some("live translation on"), "Orbiters' service holds no model here");
        // The worker let its recogniser go (it said so) and is not running: nothing to say.
        snap.n4n0.voice.recognizer_loaded = false;
        *snap.n4n0.resources = vec![row("voice worker", 40.0)];
        assert_eq!(notes(&snap), [None], "the worker not running and small: nothing to say");
        snap.n4n0.voice.running = true;
        assert_eq!(notes(&snap), [Some("speech model not loaded: it loads for the next sentence".to_string())]);
        *snap.n4n0.resources = vec![ProcessUsage { gpu_shared_mb: Some(64.0), ..row("window", 300.0) }];
        assert_eq!(rows(&snap)[0].shared, "64 MB");
    }

    /// Batch 1208: the switches beside the footprint say what each part holds now, from what is measured, and what Off gives
    /// back; translation off says the part no program can give back without restarting.
    #[test]
    fn the_switches_say_what_off_gives_back() {
        use crate::state::{ModelHeld, TranslateModel, TranslateStatus};
        use orbiters_n4n0::status::ProcessUsage;
        let mut snap = Snapshot::new(Default::default());
        let row = |role: &str, memory_mb: f32| ProcessUsage { name: role.into(), memory_mb, part: true, role: role.into(), ..Default::default() };
        // The ears: loaded (as the worker said), idle, not running, off.
        snap.settings.n4n0.enabled = true;
        snap.settings.n4n0.assistant = true;
        snap.n4n0.voice.running = true;
        snap.n4n0.voice.recognizer_loaded = true;
        *snap.n4n0.resources = vec![row("voice worker", 712.0)];
        assert_eq!(speech_switch(&snap), "Its speech recognition, N4N0's ears, holds 712 MB with the speech recogniser loaded. Off ends it and gives all of it back.");
        // Loading: big already, not loaded until the worker says so (no longer guessed from its size).
        snap.n4n0.voice.recognizer_loaded = false;
        *snap.n4n0.resources = vec![row("voice worker", 420.0)];
        assert_eq!(speech_switch(&snap), "Its speech recognition, N4N0's ears, holds 420 MB; the speech recogniser (about 700 MB) loads for the next sentence. Off ends it.");
        assert_eq!(rows(&snap)[0].note.as_deref(), Some(SPEECH_UNLOADED));
        *snap.n4n0.resources = vec![];
        assert_eq!(speech_switch(&snap), "Its speech recognition, N4N0's ears, runs while VRChat does: about 700 MB once the speech recogniser loads. Off, none of it runs.");
        snap.settings.n4n0.assistant = false;
        assert!(speech_switch(&snap).starts_with("Off: no speech recognition runs"));
        // Off, the worker still there a moment: being ended, not "Off ends it".
        *snap.n4n0.resources = vec![row("voice worker", 712.0)];
        assert!(speech_switch(&snap).starts_with("Stopping N4N0's ears"));
        // The models' download, a worker Off does not end: said, with its progress.
        snap.n4n0.voice.downloading = Some(0.42);
        assert_eq!(speech_switch(&snap), "Speech recognition is off. The speech models' download goes on (42 %) until it ends or you cancel it.");
        snap.settings.n4n0.assistant = true;
        assert!(speech_switch(&snap).starts_with("Downloading the speech models: 42 %"));
        assert_eq!(rows(&snap)[0].note.as_deref(), Some(SPEECH_DOWNLOADING));
        // Translation: in memory, Off asked while the model is still in memory or loading (stopping), going back, gone.
        snap.settings.translate.turn(true);
        snap.settings.translate.provider = orbiters_core::settings::TranslateProvider::ThisComputer;
        *snap.n4n0.resources = vec![row("overlay", 2300.0)];
        let model = |held| Some(TranslateModel { role: "overlay".into(), before_mb: Some(100.0), held });
        snap.translate.set(TranslateStatus { model: model(ModelHeld::InMemory), ..Default::default() });
        let on = translation_switch(&snap);
        assert!(on.starts_with("Translation model: 2.1 GB in memory") && on.ends_with("Off lets it go."), "{on}");
        // On but not running (no VRChat to read): nothing to give back, and nothing said of it.
        snap.translate.set(TranslateStatus::default());
        assert_eq!(translation_switch(&snap), "Translation model: 0 MB · stopped.");
        // On again while the last reader finishes: it waits for it.
        snap.translate.set(TranslateStatus { ending: true, model: model(ModelHeld::InMemory), ..Default::default() });
        assert!(translation_switch(&snap).starts_with("Starting once the last reader has finished"));
        snap.settings.translate.turn(false);
        for (held, ending) in [(ModelHeld::Loading, false), (ModelHeld::InMemory, false), (ModelHeld::Released, true)] {
            snap.translate.set(TranslateStatus { ending, model: model(held), ..Default::default() });
            assert!(translation_switch(&snap).starts_with("Stopping: the reader finishes"), "{held:?} {ending}");
        }
        snap.translate.set(TranslateStatus { model: model(ModelHeld::Released), ..Default::default() });
        assert_eq!(translation_switch(&snap), "Translation model: stopped, 2.1 GB still going back to the system.");
        *snap.n4n0.resources = vec![row("overlay", 118.0)];
        assert_eq!(translation_switch(&snap), "Off: nothing of it runs. A program that ran it keeps about 20 MB until it restarts: ONNX Runtime, which a program loads only once.");
    }

    /// Batch 1213: every reason line naming a feature that holds memory or the processor has its one-press button, and the press
    /// ends exactly that: translation's patch stops every reader (the headset's world and camera, the desktop's window), so its
    /// model is dropped as the switch drops it; the ears' ends the worker; the draft's change is the same as the patch's.
    #[test]
    fn every_line_naming_a_feature_has_a_turn_off_that_ends_it() {
        use orbiters_n4n0::status::ProcessUsage;
        let mut snap = Snapshot::new(Default::default());
        let row = |role: &str, memory_mb: f32| ProcessUsage { name: role.into(), memory_mb, part: true, role: role.into(), ..Default::default() };
        *snap.n4n0.resources = vec![row("voice worker", 712.0), row("overlay", 2300.0), row("orbit-desktop", 900.0), row("window", 300.0)];
        snap.settings.n4n0.enabled = true;
        snap.settings.n4n0.assistant = true;
        snap.n4n0.voice.running = true;
        snap.n4n0.voice.recognizer_loaded = true;
        snap.settings.translate.enabled = true;
        snap.settings.translate.window_on = true;
        snap.settings.translate.camera = true;
        snap.settings.translate.provider = orbiters_core::settings::TranslateProvider::ThisComputer;
        let offs = |snap: &Snapshot| rows(snap).into_iter().map(|r| (r.note.is_some(), r.off)).collect::<Vec<_>>();
        assert_eq!(offs(&snap), [(true, Some(TurnOff::Speech)), (true, Some(TurnOff::Translation)), (true, Some(TurnOff::Translation)), (false, None)], "every noted feature has its button");
        // Translation off: no reader may run anywhere, and the lines (and their buttons) go.
        let (after, _) = snap.settings.patched(&TurnOff::Translation.patch().unwrap());
        let mut draft: orbiters_core::settings::Settings = (*snap.settings).clone();
        TurnOff::Translation.apply(&mut draft);
        assert_eq!(serde_json::to_value(&after).unwrap(), serde_json::to_value(&draft).unwrap(), "the window's draft changes what the patch does");
        let t = &after.translate;
        assert!(!(t.enabled && !t.camera), "the headset's world reader stops");
        assert!(!crate::overlay::translate::camera_reads(t.camera, Some(true), true), "the camera's reader stops");
        assert!(!(t.enabled && t.window_on), "the desktop's window reader stops");
        snap.settings = after.into();
        assert_eq!(offs(&snap)[1..3], [(false, None), (false, None)]);
        // The ears off: the worker's button goes with the assistant; its note stays while it ends, with no button.
        let (after, _) = snap.settings.patched(&TurnOff::Speech.patch().unwrap());
        assert!(!after.n4n0.assistant && after.n4n0.enabled, "only the ears: N4N0 stays");
        snap.settings = after.into();
        assert_eq!(offs(&snap)[0], (true, None));
        // The download: a command, no setting.
        assert_eq!(TurnOff::SpeechDownload.patch(), None);
        assert!(matches!(TurnOff::SpeechDownload.command(), Some(crate::ipc::N4n0Command::CancelVoiceInstall)));
    }
}
