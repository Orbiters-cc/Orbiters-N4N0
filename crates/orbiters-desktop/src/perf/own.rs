//! This process's own memory, as Task Manager counts it, and what its heap holds (batch 1130 O, "almost 500 MB seems like
//! a lot for a lightweight companion app"): what `--gpu-bench tour` prints at each step and holds to its budget.

/// One look at this process's memory, in MB (2^20 bytes).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Own {
    /// The pages of its own in RAM: Task Manager's "Memory" column.
    pub private_working: f32,
    /// Everything it committed of its own (private bytes): the private working set, what is paged out, and the GPU driver's
    /// allocations in system memory.
    pub commit: f32,
    /// Its whole working set, the pages it shares with other programs (DLLs, mapped files) included.
    pub working: f32,
    /// The process heap (Rust's allocator and the system libraries'): allocated, and committed for it.
    pub heap_used: f32,
    pub heap_committed: f32,
    /// Its memory on the graphics cards ([`graphics_memory`]).
    pub graphics: f32,
}

/// This process's memory on the graphics cards' own chips, all cards together, in MB: Task Manager's "Dedicated GPU memory",
/// as DXGI counts it. The adapters are found once a thread (a factory costs milliseconds; the query microseconds)
/// and never let go: a main thread's are dropped while the process ends, where DXGI raises 0x87A in place of the exit code.
#[cfg(windows)]
pub fn graphics_memory() -> Option<f32> {
    use windows::core::Interface;
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIAdapter3, IDXGIFactory1, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_QUERY_VIDEO_MEMORY_INFO};
    thread_local! {
        static ADAPTERS: std::mem::ManuallyDrop<Vec<IDXGIAdapter3>> = {
            // SAFETY: plain DXGI factory and adapter queries.
            let factory = unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }.ok();
            std::mem::ManuallyDrop::new(factory.map_or_else(Vec::new, |f| (0..).map_while(|i| unsafe { f.EnumAdapters1(i) }.ok()).filter_map(|a| a.cast().ok()).collect()))
        };
    }
    ADAPTERS.with(|adapters| {
        let used: Vec<u64> = adapters
            .iter()
            .filter_map(|a| {
                let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
                // SAFETY: a read-only query of a live adapter, into a structure of ours.
                unsafe { a.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut info) }.ok().map(|()| info.CurrentUsage)
            })
            .collect();
        (!used.is_empty()).then(|| super::megabytes(used.iter().sum()))
    })
}

#[cfg(not(windows))]
pub fn graphics_memory() -> Option<f32> {
    None
}

/// This process now (zeros where neither Windows nor macOS).
pub fn now() -> Own {
    #[cfg(target_os = "macos")]
    {
        return orbiters_core::mac_memory::own_memory().map_or_else(Own::default, |m| Own {
            private_working: super::megabytes(m.phys_footprint),
            commit: super::megabytes(m.phys_footprint),
            working: super::megabytes(m.resident),
            heap_used: super::megabytes(m.heap_used),
            heap_committed: super::megabytes(m.heap_committed),
            ..Own::default()
        });
    }
    #[cfg(not(target_os = "macos"))]
    {
        let me = std::process::id();
        let scan = super::scan();
        let mut own = scan.iter().find(|p| p.pid == me).map_or_else(Own::default, |p| Own {
            private_working: super::megabytes(p.private_working),
            commit: super::megabytes(p.private),
            working: super::megabytes(p.working),
            ..Own::default()
        });
        if let Some((used, committed)) = heap() {
            own.heap_used = super::megabytes(used);
            own.heap_committed = super::megabytes(committed);
        }
        own.graphics = graphics_memory().unwrap_or(0.0);
        own
    }
}

/// The process heap's bytes allocated and committed.
#[cfg(windows)]
pub(super) fn heap() -> Option<(u64, u64)> {
    use windows::Win32::System::Memory::{GetProcessHeap, HeapSummary, HEAP_SUMMARY};
    let mut summary = HEAP_SUMMARY { cb: std::mem::size_of::<HEAP_SUMMARY>() as u32, ..Default::default() };
    // SAFETY: the process's own heap, and a structure of the size said.
    let ok = unsafe { HeapSummary(GetProcessHeap().ok()?, 0, &mut summary) };
    ok.as_bool().then_some((summary.cbAllocated as u64, summary.cbCommitted as u64))
}

#[cfg(not(windows))]
pub(super) fn heap() -> Option<(u64, u64)> {
    None
}

impl std::fmt::Display for Own {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "private working set {:.1} MB, commit {:.1} MB, working set {:.1} MB, heap {:.1} MB of {:.1} MB, graphics memory {:.1} MB", // i18n: not shown (a developer's bench)
            self.private_working, self.commit, self.working, self.heap_used, self.heap_committed, self.graphics
        )
    }
}

#[cfg(test)]
mod tests {
    /// A process has memory of its own, and the heap holds what was just allocated in it.
    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn this_process_is_measured() {
        // Other tests share this process and move its memory: several tries, one clean reading is enough.
        let mut tries = 0;
        let (before, held, after) = loop {
            let before = super::now();
            let held: Vec<u8> = vec![1; 64 << 20];
            let after = super::now();
            tries += 1;
            if after.commit - before.commit > 60.0 || tries == 20 {
                break (before, held, after);
            }
            drop(held);
            std::thread::sleep(std::time::Duration::from_millis(50));
        };
        assert!(before.private_working > 0.0 && before.commit >= before.private_working * 0.5 && before.working >= before.private_working, "{before}");
        assert!(after.commit - before.commit > 60.0, "64 MB more committed: {before} / {after}");
        assert!(held.iter().map(|b| *b as usize).sum::<usize>() == 64 << 20);
    }
}
