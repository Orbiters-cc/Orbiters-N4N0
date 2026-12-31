//! The graphics card's use over time, from Windows' own performance counters (what Task Manager's GPU columns read):
//! `\GPU Engine(*)\Utilization Percentage`, `\GPU Process Memory(*)\Dedicated Usage` and `\GPU Adapter Memory(*)\Dedicated
//! Usage`. Their instances are named `pid_<pid>_luid_…_engtype_<kind>`: no other process is opened, attached or read, VRChat's
//! included. One query stays open; each [`Gpu::sample`] collects it once, so a percentage is the average since the sample before.
//! Used by the beta's performance figures (`crate::usage::perf`), only while the usage statistics are on.

use std::collections::HashMap;

/// The graphics cards over the last interval: percentages of an engine's time (Task Manager's way: for a process, or several
/// together, the busiest engine, their uses of each engine added first; for a card, the busiest engine of all processes
/// together), dedicated memory in MB. An engine is one of one card's (`luid_…_phys_0_eng_3`): engines of the same kind on two
/// cards, or two engines of one, are never added together (batch 1208, verification L1: 40 % of the Intel UHD 770 and 50 % of
/// the RTX 4080 read 90 %).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GpuNow {
    /// The busiest engine of the card shown ([`GpuNow::shown`] chooses it; the busiest card's when nothing is known).
    pub system: f32,
    /// Dedicated memory in use on that card.
    pub vram_used_mb: f32,
    /// By process id: (percent: its busiest engine of all cards, dedicated MB of all cards).
    pub by_pid: HashMap<u32, (f32, f32)>,
    /// By process id: shared GPU memory (the computer's memory the graphics card uses for it), MB (round 7 of batch 1201 C).
    pub shared_by_pid: HashMap<u32, f32>,
    /// Each process's use of each engine: (pid, engine, percent); the engine's card is its [`card_of`].
    pub engines: Vec<(u32, String, f32)>,
    /// Each process's dedicated memory on each card: (pid, card, MB).
    pub memory: Vec<(u32, String, f32)>,
    /// Each card's dedicated memory in use, MB.
    pub cards_mb: Vec<(String, f32)>,
    /// The cards' names (DXGI's), by card.
    pub names: Vec<(String, String)>,
    /// What each card can hold (DXGI's), MB: in its own memory, and with what it may take of the computer's.
    pub totals_mb: Vec<(String, f32, f32)>,
}

/// The card shown beside VRChat: which, and the shares of N4N0's processes, of VRChat's and of all on it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShownCard {
    /// Which card: `luid_0x…_0x…_phys_0` (two cards of the same name still differ).
    pub id: String,
    /// It is VRChat's: VRChat runs and holds its graphics memory there. Otherwise it is N4N0's, or the busiest, and never said
    /// to be VRChat's (re-check of batch 1208: before VRChat started, the Intel card was called "VRChat's render card").
    pub of_vrchat: bool,
    /// Its name ("NVIDIA GeForce RTX 4080"), when DXGI gave one.
    pub name: Option<String>,
    pub ours: Option<f32>,
    pub vrchat: Option<f32>,
    pub whole: f32,
    /// Its dedicated memory in use, MB.
    pub vram_mb: Option<f32>,
}

impl GpuNow {
    /// The use of these processes together: on each engine their uses added, the busiest engine (of every card), capped at
    /// 100; memory added.
    pub fn of(&self, pids: &[u32]) -> (f32, f32) {
        let mb = pids.iter().filter_map(|p| self.by_pid.get(p)).map(|(_, m)| m).sum();
        (busiest(self.engines.iter().filter(|(p, _, _)| pids.contains(p)), None), mb)
    }

    /// The dedicated memory of these processes together, MB, without the cards where one of them claims more than can be there; none when
    /// nothing is left. Windows' counter for a process goes on growing by a picture for every capture of a window that ended, and the
    /// card holds none of them (2026-12-30).
    pub fn memory_of(&self, pids: &[u32]) -> Option<f32> {
        // The card's own count of what all have there is the measure, not its memory: a card inside the processor has next to none of its
        // own (128 to 512 MB), and Windows may well count more there. (A quarter over: the two are not of one moment.)
        let most = |card: &str| {
            let (_, own, all) = self.totals_mb.iter().find(|(c, own, _)| c == card && *own > 0.0)?;
            Some(self.cards_mb.iter().find(|(c, _)| c == card).map_or(*all, |(_, used)| own.max(used * 1.25)))
        };
        let theirs = || self.memory.iter().filter(|(p, _, _)| pids.contains(p));
        let wrong: Vec<&str> = theirs().filter(|(_, card, mb)| most(card).is_some_and(|most| *mb > most)).map(|(_, card, _)| card.as_str()).collect();
        if wrong.is_empty() {
            return Some(self.of(pids).1);
        }
        Some(theirs().filter(|(_, card, _)| !wrong.contains(&card.as_str())).map(|(_, _, mb)| mb).sum()).filter(|mb| *mb > 0.0)
    }

    /// As [`Self::of`], on one card only.
    pub fn of_on(&self, pids: &[u32], card: &str) -> f32 {
        busiest(self.engines.iter().filter(|(p, _, _)| pids.contains(p)), Some(card))
    }

    /// The busiest engine of all cards, by all processes but these.
    pub fn of_others(&self, not: &[u32]) -> f32 {
        busiest(self.engines.iter().filter(|(p, _, _)| !not.contains(p)), None)
    }

    /// The busiest engine of `card`, all processes together.
    pub fn card(&self, card: &str) -> f32 {
        busiest(self.engines.iter(), Some(card))
    }

    /// The shared GPU memory of these processes together, MB.
    pub fn shared_of(&self, pids: &[u32]) -> f32 {
        pids.iter().filter_map(|p| self.shared_by_pid.get(p)).sum()
    }

    /// The card VRChat renders on (where it holds the most dedicated memory: steadier than its busiest engine), else N4N0's,
    /// else the card with the most in use; none without a card.
    /// Whether it is VRChat's comes with it.
    pub fn shown_card(&self, vrchat: &[u32], ours: &[u32]) -> Option<(String, bool)> {
        let most_of = |pids: &[u32]| {
            let mut per: HashMap<&str, f32> = HashMap::new();
            for (p, card, mb) in &self.memory {
                if pids.contains(p) {
                    *per.entry(card.as_str()).or_default() += mb;
                }
            }
            per.into_iter().filter(|(_, mb)| *mb > 0.0).max_by(|a, b| a.1.total_cmp(&b.1)).map(|(c, _)| c.to_string())
        };
        most_of(vrchat).map(|c| (c, true)).or_else(|| most_of(ours).or_else(|| self.cards_mb.iter().max_by(|a, b| a.1.total_cmp(&b.1)).map(|(c, _)| c.clone())).map(|c| (c, false)))
    }

    /// The card shown beside VRChat ([`Self::shown_card`]) and the shares there.
    pub fn shown(&self, vrchat: &[u32], ours: &[u32]) -> Option<ShownCard> {
        let (card, of_vrchat) = self.shown_card(vrchat, ours)?;
        Some(ShownCard {
            id: card.clone(),
            of_vrchat,
            name: self.names.iter().find(|(c, _)| *c == card).map(|(_, n)| n.clone()),
            ours: (!ours.is_empty()).then(|| self.of_on(ours, &card)),
            vrchat: (!vrchat.is_empty()).then(|| self.of_on(vrchat, &card)),
            whole: self.card(&card),
            vram_mb: self.cards_mb.iter().find(|(c, _)| *c == card).map(|(_, mb)| *mb),
        })
    }
}

/// The busiest engine of these uses (on `card` only, when given): each engine's uses added, capped at 100.
fn busiest<'a>(uses: impl Iterator<Item = &'a (u32, String, f32)>, card: Option<&str>) -> f32 {
    let mut per: HashMap<&str, f32> = HashMap::new();
    for (_, engine, v) in uses {
        if card.is_none_or(|c| card_of(engine) == c) {
            *per.entry(engine.as_str()).or_default() += v;
        }
    }
    per.values().copied().fold(0.0, f32::max).min(100.0)
}

/// An instance of the counters: `pid_1234_luid_0x00000000_0x0000D1E8_phys_0_eng_3_engtype_3D` → (1234, its engine
/// `luid_0x00000000_0x0000D1E8_phys_0_eng_3`, "3D"); a memory instance (`…_phys_0`) has its card for engine and no kind.
pub fn instance(name: &str) -> Option<(u32, &str, &str)> {
    let rest = name.strip_prefix("pid_")?;
    let (pid, rest) = rest.split_once('_')?;
    let pid = pid.parse().ok()?;
    let (engine, kind) = rest.rsplit_once("_engtype_").unwrap_or((rest, ""));
    engine.starts_with("luid_").then_some((pid, engine, kind))
}

/// An engine's card, `luid_0x00000000_0x0000D1E8_phys_0` (a card is a LUID and its physical index).
pub fn card_of(engine: &str) -> &str {
    engine.find("_eng_").map_or(engine, |at| &engine[..at])
}

/// The engine readings (instance name, percent) per process and engine: `None` when there are none, a failed or empty read
/// (a gap in the graph, never a measured zero).
pub fn engines(readings: &[(String, f64)]) -> Option<Vec<(u32, String, f32)>> {
    let mut out: Vec<(u32, String, f32)> = Vec::new();
    for (name, value) in readings {
        let Some((pid, engine, _)) = instance(name) else { continue };
        match out.iter_mut().find(|(p, e, _)| *p == pid && e == engine) {
            Some(e) => e.2 += *value as f32,
            None => out.push((pid, engine.to_string(), *value as f32)),
        }
    }
    (!out.is_empty()).then_some(out)
}

/// What one sample read, put together ([`Gpu::sample`]; apart from it for the tests): the engines, each process's dedicated
/// and shared memory by card, each card's in use, the cards' names.
pub fn now_of(engines: Vec<(u32, String, f32)>, process_memory: &[(String, f64)], shared: &[(String, f64)], adapters: &[(String, f64)], names: &[(String, String)]) -> GpuNow {
    let mut by_pid: HashMap<u32, (f32, f32)> = HashMap::new();
    let mut pids: Vec<u32> = engines.iter().map(|(p, _, _)| *p).collect();
    pids.sort_unstable();
    pids.dedup();
    let mut now = GpuNow { engines, names: names.to_vec(), ..Default::default() };
    for pid in pids {
        by_pid.insert(pid, (now.of(&[pid]).0, 0.0));
    }
    for (name, bytes) in process_memory {
        if let Some((pid, card, _)) = instance(name) {
            let mb = (*bytes / 1048576.0) as f32;
            by_pid.entry(pid).or_default().1 += mb;
            now.memory.push((pid, card_of(card).to_string(), mb));
        }
    }
    for (name, bytes) in shared {
        if let Some((pid, _, _)) = instance(name) {
            *now.shared_by_pid.entry(pid).or_default() += (*bytes / 1048576.0) as f32;
        }
    }
    // `luid_0x00000000_0x0000D1E8_phys_0` (the adapter's instance has no process).
    for (name, bytes) in adapters {
        let card = card_of(name).to_string();
        let mb = (*bytes / 1048576.0) as f32;
        match now.cards_mb.iter_mut().find(|(c, _)| *c == card) {
            Some(c) => c.1 += mb,
            None => now.cards_mb.push((card, mb)),
        }
    }
    now.by_pid = by_pid;
    // Without a process to go by: the card with the most in use (the one games use).
    let card = now.shown_card(&[], &[]).map(|(c, _)| c);
    now.system = card.as_deref().map_or(0.0, |c| now.card(c));
    now.vram_used_mb = card.as_deref().and_then(|c| now.cards_mb.iter().find(|(k, _)| k == c)).map_or(0.0, |(_, mb)| *mb);
    now
}

/// The graphics cards by `luid_0x…_0x…_phys_0`, from DXGI: the name the Live view says, and what it can hold, MB ([`GpuNow::totals_mb`]).
#[cfg(windows)]
fn cards() -> Vec<(String, String, [f32; 2])> {
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};
    // SAFETY: a factory made here; each adapter and its description read and dropped here.
    let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else { return Vec::new() };
    let mut out = Vec::new();
    for i in 0..16u32 {
        let Ok(adapter) = (unsafe { factory.EnumAdapters1(i) }) else { break };
        let Ok(desc) = (unsafe { adapter.GetDesc1() }) else { continue };
        let end = desc.Description.iter().position(|c| *c == 0).unwrap_or(desc.Description.len());
        let name = String::from_utf16_lossy(&desc.Description[..end]).trim().to_string();
        let card = format!("luid_0x{:08X}_0x{:08X}_phys_0", desc.AdapterLuid.HighPart as u32, desc.AdapterLuid.LowPart);
        let mb = |bytes: usize| (bytes as f64 / 1048576.0) as f32;
        out.push((card, name, [mb(desc.DedicatedVideoMemory), mb(desc.DedicatedVideoMemory + desc.SharedSystemMemory)]));
    }
    out
}

#[cfg(windows)]
pub struct Gpu {
    query: windows::Win32::System::Performance::PDH_HQUERY,
    engine: windows::Win32::System::Performance::PDH_HCOUNTER,
    process_memory: windows::Win32::System::Performance::PDH_HCOUNTER,
    shared_memory: windows::Win32::System::Performance::PDH_HCOUNTER,
    adapter_memory: windows::Win32::System::Performance::PDH_HCOUNTER,
    primed: bool,
    /// The cards' names and memory, read once: one that comes later has no name here, and what is said of its memory is taken as it is.
    cards: Vec<(String, String, [f32; 2])>,
}

// SAFETY: the query's handles are used by one thread at a time (behind the owner's `&mut`).
#[cfg(windows)]
unsafe impl Send for Gpu {}

#[cfg(windows)]
impl Gpu {
    /// The query, or `None` where Windows has no GPU counters (older drivers, a virtual machine).
    pub fn open() -> Option<Self> {
        use windows::core::w;
        use windows::Win32::System::Performance::*;
        let mut query = PDH_HQUERY::default();
        // SAFETY: out-parameters on the stack; the paths are static texts.
        unsafe {
            if PdhOpenQueryW(windows::core::PCWSTR::null(), 0, &mut query) != 0 {
                return None;
            }
            let mut engine = PDH_HCOUNTER::default();
            let mut process_memory = PDH_HCOUNTER::default();
            let mut adapter_memory = PDH_HCOUNTER::default();
            let mut shared_memory = PDH_HCOUNTER::default();
            let ok = PdhAddEnglishCounterW(query, w!("\\GPU Engine(*)\\Utilization Percentage"), 0, &mut engine) == 0;
            let _ = PdhAddEnglishCounterW(query, w!("\\GPU Process Memory(*)\\Dedicated Usage"), 0, &mut process_memory);
            let _ = PdhAddEnglishCounterW(query, w!("\\GPU Adapter Memory(*)\\Dedicated Usage"), 0, &mut adapter_memory);
            let _ = PdhAddEnglishCounterW(query, w!("\\GPU Process Memory(*)\\Shared Usage"), 0, &mut shared_memory);
            if !ok {
                PdhCloseQuery(query);
                return None;
            }
            Some(Self { query, engine, process_memory, shared_memory, adapter_memory, primed: false, cards: cards() })
        }
    }

    fn read(&self, counter: windows::Win32::System::Performance::PDH_HCOUNTER) -> Vec<(String, f64)> {
        use windows::Win32::System::Performance::*;
        if counter.is_invalid() {
            return Vec::new();
        }
        const NOCAP100: u32 = 0x8000;
        let format = PDH_FMT(PDH_FMT_DOUBLE.0 | NOCAP100);
        let (mut bytes, mut count) = (0u32, 0u32);
        // SAFETY: the first call asks the size; the second fills a buffer of that size, aligned for the items; the names point into it.
        unsafe {
            if PdhGetFormattedCounterArrayW(counter, format, &mut bytes, &mut count, None) != PDH_MORE_DATA || bytes == 0 {
                return Vec::new();
            }
            let mut buffer = vec![0u64; (bytes as usize).div_ceil(8)];
            let items = buffer.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
            if PdhGetFormattedCounterArrayW(counter, format, &mut bytes, &mut count, Some(items)) != 0 {
                return Vec::new();
            }
            let items = std::slice::from_raw_parts(items, count as usize);
            items
                .iter()
                .filter(|i| i.FmtValue.CStatus == 0 || i.FmtValue.CStatus == 1)
                .map(|i| (i.szName.to_string().unwrap_or_default(), i.FmtValue.Anonymous.doubleValue))
                .collect()
        }
    }

    /// The use since the last call (`None` the first time: a percentage needs two readings).
    pub fn sample(&mut self) -> Option<GpuNow> {
        use windows::Win32::System::Performance::PdhCollectQueryData;
        // SAFETY: an open query.
        if unsafe { PdhCollectQueryData(self.query) } != 0 {
            return None;
        }
        if !std::mem::replace(&mut self.primed, true) {
            return None;
        }
        // A failed or empty read of the engines is no reading (a gap), never a measured zero.
        let engines = engines(&self.read(self.engine))?;
        let names: Vec<_> = self.cards.iter().map(|(card, name, _)| (card.clone(), name.clone())).collect();
        let mut now = now_of(engines, &self.read(self.process_memory), &self.read(self.shared_memory), &self.read(self.adapter_memory), &names);
        now.totals_mb = self.cards.iter().map(|(card, _, [own, all])| (card.clone(), *own, *all)).collect();
        Some(now)
    }
}

#[cfg(windows)]
impl Drop for Gpu {
    fn drop(&mut self) {
        // SAFETY: the query opened in `open`, closed once.
        unsafe {
            windows::Win32::System::Performance::PdhCloseQuery(self.query);
        }
    }
}

/// Elsewhere (macOS) there are no such counters: nothing is sent for the graphics card.
#[cfg(not(windows))]
pub struct Gpu;

#[cfg(not(windows))]
impl Gpu {
    pub fn open() -> Option<Self> {
        None
    }
    pub fn sample(&mut self) -> Option<GpuNow> {
        None
    }
}

/// The graphics card over several readings: each engine's mean over their time, the memory as last read. What one reading over the
/// whole of it would have said, for the statistics' samples (`crate::usage::perf`), from the readings the recorder makes anyway.
#[derive(Default)]
pub struct Mean {
    engines: HashMap<(u32, String), f32>,
    seconds: f32,
    last: Option<GpuNow>,
}

impl Mean {
    /// A reading over the last `seconds`.
    pub fn add(&mut self, now: &GpuNow, seconds: f32) {
        for (pid, engine, percent) in now.engines.iter().filter(|(_, _, percent)| *percent > 0.0) {
            *self.engines.entry((*pid, engine.clone())).or_default() += percent * seconds;
        }
        self.seconds += seconds;
        self.last = Some(now.clone());
    }

    pub fn now(self) -> Option<GpuNow> {
        let (mut now, seconds) = (self.last?, self.seconds.max(1e-3));
        now.engines = self.engines.into_iter().map(|((pid, engine), sum)| (pid, engine, sum / seconds)).collect();
        for (pid, uses) in now.by_pid.iter_mut() {
            uses.0 = busiest(now.engines.iter().filter(|(p, _, _)| p == pid), None);
        }
        now.system = now.shown_card(&[], &[]).map_or(0.0, |(card, _)| now.card(&card));
        Some(now)
    }
}

#[cfg(test)]
mod mean_tests {
    use super::*;

    /// The statistics' figure stays the mean over their own sample when the recorder reads oftener: a second at full use in ten is
    /// 10 %, not the last reading's nothing.
    #[test]
    fn a_sample_is_the_mean_of_the_readings_in_it() {
        let card = "luid_a_phys_0";
        let read = |percent: f64| {
            let r = |n: &str, v: f64| (n.to_string(), v);
            now_of(engines(&[r(&format!("pid_1_{card}_eng_0_engtype_3D"), percent)]).unwrap(), &[], &[], &[r(card, 1048576.0)], &[])
        };
        let mut mean = Mean::default();
        mean.add(&read(100.0), 1.0);
        mean.add(&read(0.0), 9.0);
        let now = mean.now().unwrap();
        assert_eq!((now.of(&[1]).0, now.system, now.vram_used_mb), (10.0, 10.0, 1.0));
        assert!(Mean::default().now().is_none());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engine_instances_add_up_as_task_manager_shows_them() {
        assert_eq!(instance("pid_1234_luid_0x00000000_0x0000D1E8_phys_0_eng_0_engtype_3D"), Some((1234, "luid_0x00000000_0x0000D1E8_phys_0_eng_0", "3D")));
        assert_eq!(instance("pid_88_luid_0x00000000_0x0000D1E8_phys_0"), Some((88, "luid_0x00000000_0x0000D1E8_phys_0", "")));
        assert_eq!(instance("luid_0x0_phys_0"), None);
        assert_eq!(card_of("luid_0x00000000_0x0000D1E8_phys_0_eng_3"), "luid_0x00000000_0x0000D1E8_phys_0");
        let r = |n: &str, v: f64| (n.to_string(), v);
        let engines = engines(&[
            r("pid_1_luid_a_phys_0_eng_0_engtype_3D", 40.0),
            r("pid_1_luid_a_phys_0_eng_1_engtype_3D", 5.0),
            r("pid_1_luid_a_phys_0_eng_2_engtype_Copy", 60.0),
            r("pid_2_luid_a_phys_0_eng_0_engtype_3D", 30.0),
            r("pid_2_luid_a_phys_0_eng_1_engtype_3D", 8.0),
        ])
        .unwrap();
        let now = now_of(engines, &[r("pid_1_luid_a_phys_0", 100.0 * 1048576.0), r("pid_2_luid_a_phys_0", 50.0 * 1048576.0)], &[], &[r("luid_a_phys_0", 150.0 * 1048576.0)], &[]);
        // A process: its busiest engine (Copy 60 over 3D engine 0's 40; two 3D engines never added together).
        assert_eq!(now.by_pid[&1], (60.0, 100.0));
        assert_eq!(now.by_pid[&2], (30.0, 50.0));
        // The card: the busiest engine of all (3D engine 0: 40 + 30), not the kinds added (3D 83).
        assert_eq!(now.system, 70.0);
        // Processes together: each engine's uses added first, then the busiest (70 on engine 0), not their busiest added (90).
        assert_eq!(now.of(&[1, 2, 3]), (70.0, 150.0));
        // Nothing read: a gap, not a zero.
        assert_eq!(super::engines(&[]), None);
    }

    /// Batch 1208, verification L1: this computer has two cards (an Intel UHD 770 and an RTX 4080), and the app's window may be
    /// on either. Their engines are never added together: the card shown is the one VRChat renders on, by name, and N4N0's
    /// share is its share there.
    #[test]
    fn two_cards_are_never_added_together() {
        let r = |n: &str, v: f64| (n.to_string(), v);
        let (intel, nvidia) = ("luid_0x00000000_0x0000AAAA_phys_0", "luid_0x00000000_0x0000BBBB_phys_0");
        let at = |card: &str, rest: &str| format!("{card}_{rest}");
        let engines = engines(&[
            // N4N0's window (pid 10) on the Intel card, its overlay (pid 11) on the RTX; VRChat (pid 20) on the RTX.
            r(&format!("pid_10_{}", at(intel, "eng_0_engtype_3D")), 40.0),
            r(&format!("pid_11_{}", at(nvidia, "eng_0_engtype_3D")), 4.0),
            r(&format!("pid_20_{}", at(nvidia, "eng_0_engtype_3D")), 46.0),
            r(&format!("pid_20_{}", at(nvidia, "eng_5_engtype_Copy")), 10.0),
        ])
        .unwrap();
        let mb = |pid: u32, card: &str, mb: f64| r(&format!("pid_{pid}_{card}"), mb * 1048576.0);
        let names = vec![(intel.to_string(), "Intel(R) UHD Graphics 770".to_string()), (nvidia.to_string(), "NVIDIA GeForce RTX 4080".to_string())];
        let now = now_of(engines, &[mb(10, intel, 80.0), mb(11, nvidia, 120.0), mb(20, nvidia, 5000.0)], &[], &[r(intel, 300.0 * 1048576.0), r(nvidia, 9000.0 * 1048576.0)], &names);
        // Never 90 (the two cards' 3D engines added): the RTX's busiest engine.
        assert_eq!(now.system, 50.0);
        let shown = now.shown(&[20], &[10, 11]).unwrap();
        assert_eq!(shown, ShownCard { id: nvidia.into(), of_vrchat: true, name: Some("NVIDIA GeForce RTX 4080".into()), ours: Some(4.0), vrchat: Some(46.0), whole: 50.0, vram_mb: Some(9000.0) });
        // N4N0 over all its cards (the Footprint's column, Task Manager's): its busiest engine of either, not 44.
        assert_eq!(now.of(&[10, 11]).0, 40.0);
        // VRChat not running: the card N4N0 holds the most memory on, never said to be VRChat's.
        let before = now.shown(&[], &[10, 11]).unwrap();
        assert_eq!((before.name.as_deref(), before.of_vrchat), (Some("NVIDIA GeForce RTX 4080"), false));
        assert_eq!(now.shown(&[], &[10]).unwrap(), ShownCard { id: intel.into(), of_vrchat: false, name: Some("Intel(R) UHD Graphics 770".into()), ours: Some(40.0), vrchat: None, whole: 40.0, vram_mb: Some(300.0) });
        // VRChat started but holds no graphics memory yet: still not called its card.
        assert!(!now.shown(&[99], &[10]).unwrap().of_vrchat);
    }

    /// Only what cannot be is left out: not the true figure of a card inside the processor, nor the other card's.
    #[test]
    fn only_memory_that_cannot_be_there_is_left_out() {
        let (inside, own) = ("luid_0x00000000_0x0000AAAA_phys_0", "luid_0x00000000_0x0000BBBB_phys_0");
        let now = super::GpuNow {
            by_pid: [(1, (0.0, 250.0)), (2, (0.0, 408_080.0)), (3, (0.0, 408_000.0))].into_iter().collect(),
            memory: vec![(1, inside.into(), 250.0), (2, inside.into(), 80.0), (2, own.into(), 408_000.0), (3, own.into(), 408_000.0)],
            cards_mb: vec![(inside.into(), 330.0), (own.into(), 9000.0)],
            totals_mb: vec![(inside.into(), 128.0, 16_000.0), (own.into(), 16_000.0, 48_000.0)],
            ..Default::default()
        };
        assert_eq!([now.memory_of(&[1]), now.memory_of(&[2]), now.memory_of(&[3]), now.memory_of(&[1, 2])], [Some(250.0), Some(80.0), None, Some(330.0)]);
    }
}
