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
    /// A process of the row above's program.
    pub part: bool,
    pub ram: String,
    pub cpu: String,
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
pub const SPEECH_UNLOADED: &str = mark("speech model not loaded: it loads for the next sentence");
pub const TRANSLATION_LOADED: &str = mark("live translation: its model is in memory");
pub const TRANSLATION_ON: &str = mark("live translation on");
/// What a process holds when its model is in it, MB.
const SPEECH_MODEL_MB: f32 = 300.0;
const TRANSLATION_MODEL_MB: f32 = 600.0;

/// What a row holds that explains its size, when it can be said.
fn note_of(p: &orbiters_n4n0::status::ProcessUsage, snap: &Snapshot) -> Option<String> {
    let t = &snap.settings.translate;
    match p.role.as_str() {
        "voice worker" if p.memory_mb >= SPEECH_MODEL_MB => Some(tr(SPEECH_LOADED).to_string()), // i18n: not shown (a process's role)
        "voice worker" if snap.n4n0.voice.running => Some(tr(SPEECH_UNLOADED).to_string()), // i18n: not shown (a process's role)
        "overlay" | "orbit-desktop" if t.enabled => { // i18n: not shown (processes' roles)
            let local = t.provider == orbiters_core::settings::TranslateProvider::ThisComputer;
            Some(tr(if local && p.memory_mb >= TRANSLATION_MODEL_MB { TRANSLATION_LOADED } else { TRANSLATION_ON }).to_string())
        }
        _ => None,
    }
}
/// What a cell says when that number cannot be given.
pub const NONE: &str = "—";

/// Memory in words: "179 MB", "1.0 GB".
pub fn mb(mb: f32) -> String {
    if mb >= 1000.0 {
        format!("{:.1} GB", mb / 1024.0)
    } else {
        format!("{:.0} MB", mb.max(0.0))
    }
}

/// The logical processors of this computer.
pub fn cores() -> f32 {
    std::thread::available_parallelism().map_or(1.0, |n| n.get() as f32)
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
    let n = cores();
    snap.n4n0
        .resources
        .iter()
        .map(|p| Row {
            name: p.name.clone(),
            note: note_of(p, snap),
            part: p.part,
            ram: mb(p.memory_mb),
            cpu: cpu(p.cpu_percent, n),
            gpu: p.gpu_percent.map_or_else(|| NONE.to_string(), |g| format!("{g:.0} %")),
            vram: p.gpu_mb.map_or_else(|| NONE.to_string(), mb),
            shared: p.gpu_shared_mb.map_or_else(|| NONE.to_string(), mb),
        })
        .collect()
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
    let m = &snap.footprint;
    if m.gpu_unavailable {
        Some(tr(if cfg!(windows) { mark("Windows' graphics counters do not answer here: no GPU figures.") } else { mark("GPU figures are given on Windows only.") }))
    } else if !m.watched || snap.n4n0.resources.iter().all(|r| r.gpu_percent.is_none()) {
        Some(tr(mark("Measuring the graphics card…")))
    } else {
        None
    }
}

/// A panel showing these asks for them, at most every two seconds (`id`: where the last ask is kept).
pub fn watch(ctx: &egui::Context, ctl: &Ctl) {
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
        let rows = rows(&snap);
        assert_eq!(rows[0].note, None);
        assert_eq!(rows[0].gpu, NONE);
        assert_eq!(rows[1].note.as_deref(), Some("speech model in memory (it is let go after five idle minutes)"));
        assert_eq!((rows[1].ram.as_str(), rows[1].gpu.as_str(), rows[1].vram.as_str()), ("1.0 GB", "1 %", "12 MB"));
        assert_eq!(machine(&snap), None);
        snap.footprint = crate::parts::footprint::Machine { cores: 16, cpu_percent: Some(23.0), memory_total_mb: Some(32_768.0), memory_used_mb: Some(18_432.0), gpu_percent: Some(61.0), vram_used_mb: Some(9000.0), watched: true, gpu_unavailable: false };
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
        let notes = |snap: &Snapshot| rows(snap).into_iter().map(|r| r.note).collect::<Vec<_>>();
        assert_eq!(notes(&snap), [Some("speech model in memory (it is let go after five idle minutes)".to_string()), None, None, None], "translation off");
        snap.settings.translate.enabled = true;
        snap.settings.translate.provider = orbiters_core::settings::TranslateProvider::ThisComputer;
        assert_eq!(notes(&snap)[1..], [Some("live translation: its model is in memory".to_string()), Some("live translation on".into()), None]);
        snap.settings.translate.provider = orbiters_core::settings::TranslateProvider::Orbiters;
        assert_eq!(notes(&snap)[1].as_deref(), Some("live translation on"), "Orbiters' service holds no model here");
        *snap.n4n0.resources = vec![row("voice worker", 40.0)];
        assert_eq!(notes(&snap), [None], "the worker not running and small: nothing to say");
        snap.n4n0.voice.running = true;
        assert_eq!(notes(&snap), [Some("speech model not loaded: it loads for the next sentence".to_string())]);
        *snap.n4n0.resources = vec![ProcessUsage { gpu_shared_mb: Some(64.0), ..row("window", 300.0) }];
        assert_eq!(rows(&snap)[0].shared, "64 MB");
    }
}
