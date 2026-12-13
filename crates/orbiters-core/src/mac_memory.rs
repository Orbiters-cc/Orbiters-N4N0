//! What macOS says about system memory and this process's own memory. Shared by the desktop app
//! (`perf::own`, `perf::memory_mb`), the voice worker (`free_memory` for tight-memory idle unload),
//! and the reconstruction worker (`apple`).

/// This computer's physical memory, bytes.
pub fn physical_memory() -> Option<u64> {
    let mut bytes = 0u64;
    let mut size = std::mem::size_of::<u64>();
    // SAFETY: a NUL-terminated name, an out-parameter and its size; nothing is written to the system.
    let failed = unsafe { libc::sysctlbyname(c"hw.memsize".as_ptr(), (&raw mut bytes).cast(), &mut size, std::ptr::null_mut(), 0) };
    (failed == 0 && bytes > 0).then_some(bytes)
}

/// Memory the system gives up without touching anything in use now, bytes: free, inactive and purgeable pages. It does
/// not count what compressing other programs' memory would free as well, so a run takes less than it could rather than
/// pushing them out. It leaves the compressor's own pages in, as Activity Monitor does: sysinfo's `available_memory`
/// subtracts them and said 0 with 4 GB of inactive pages on a 16 GB Mac that was compiling.
pub fn available_memory() -> Option<u64> {
    let mut stats: libc::vm_statistics64 = unsafe { std::mem::zeroed() };
    let mut count = libc::HOST_VM_INFO64_COUNT;
    // SAFETY: the out-parameter and its size in words are what HOST_VM_INFO64 asks for.
    #[allow(deprecated)]
    let result = unsafe { libc::host_statistics64(libc::mach_host_self(), libc::HOST_VM_INFO64, (&raw mut stats).cast(), &mut count) };
    if result != libc::KERN_SUCCESS {
        return None;
    }
    // SAFETY: a read of a constant of the system.
    let page = u64::try_from(unsafe { libc::sysconf(libc::_SC_PAGESIZE) }).ok()?;
    Some((u64::from(stats.free_count) + u64::from(stats.inactive_count) + u64::from(stats.purgeable_count)) * page)
}

/// This process's own memory as macOS counts it, bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OwnMemory {
    /// Physical footprint (`ri_phys_footprint`): Activity Monitor's "Memory" column and `footprint`'s total,
    /// including private dirty pages, compressed pages, and graphics allocations charged to this process.
    pub phys_footprint: u64,
    /// Resident set size (`mach_task_basic_info.resident_size`).
    pub resident: u64,
    /// System malloc heap bytes currently in use across all zones (`malloc_zone_statistics(NULL, ...)`).
    pub heap_used: u64,
    /// System malloc heap bytes currently allocated from the OS across all zones.
    pub heap_committed: u64,
}

#[repr(C)]
struct MallocStatistics {
    blocks_in_use: u32,
    size_in_use: usize,
    max_size_in_use: usize,
    size_allocated: usize,
}

#[repr(C)]
struct MachTimeValue {
    seconds: u32,
    microseconds: i32,
}

#[repr(C)]
struct MachTaskBasicInfo {
    virtual_size: u64,
    resident_size: u64,
    resident_size_max: u64,
    user_time: MachTimeValue,
    system_time: MachTimeValue,
    policy: i32,
    suspend_count: i32,
}

const MACH_TASK_BASIC_INFO: u32 = 20;

extern "C" {
    fn malloc_zone_statistics(zone: *mut std::ffi::c_void, stats: *mut MallocStatistics);
    fn task_info(target_task: libc::mach_port_t, flavor: u32, task_info_out: *mut i32, task_info_out_cnt: *mut u32) -> libc::kern_return_t;
}

/// Reads this process's physical footprint, resident size, and malloc heap totals.
pub fn own_memory() -> Option<OwnMemory> {
    let mut rusage: libc::rusage_info_v4 = unsafe { std::mem::zeroed() };
    // SAFETY: querying this process's own rusage_info_v4 into a correctly sized buffer.
    let rc = unsafe { libc::proc_pid_rusage(libc::getpid(), libc::RUSAGE_INFO_V4, (&raw mut rusage).cast()) };
    if rc != 0 {
        return None;
    }

    let mut basic: MachTaskBasicInfo = unsafe { std::mem::zeroed() };
    let mut count = (std::mem::size_of::<MachTaskBasicInfo>() / std::mem::size_of::<i32>()) as u32;
    // SAFETY: querying mach_task_self() with MACH_TASK_BASIC_INFO and its exact natural_t word count.
    #[allow(deprecated)]
    let resident = if unsafe { task_info(libc::mach_task_self(), MACH_TASK_BASIC_INFO, (&raw mut basic).cast(), &mut count) } == libc::KERN_SUCCESS {
        basic.resident_size
    } else {
        0
    };

    let mut heap = MallocStatistics { blocks_in_use: 0, size_in_use: 0, max_size_in_use: 0, size_allocated: 0 };
    // SAFETY: NULL zone asks macOS for the aggregate across all malloc zones.
    unsafe { malloc_zone_statistics(std::ptr::null_mut(), &mut heap) };

    Some(OwnMemory {
        phys_footprint: rusage.ri_phys_footprint,
        resident,
        heap_used: heap.size_in_use as u64,
        heap_committed: heap.size_allocated as u64,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_system_says_how_much_memory_it_has() {
        let total = physical_memory().expect("hw.memsize");
        let available = available_memory().expect("host_statistics64");
        assert!(total >= 4 << 30 && total < 1 << 44, "{total}");
        assert!(available < total, "{available} of {total}");
    }

    #[test]
    fn this_process_memory_tracks_a_64_mb_allocation() {
        let before = own_memory().expect("own_memory");
        assert!(before.phys_footprint > 0 && before.resident > 0, "{before:?}");
        let held: Vec<u8> = vec![1; 64 << 20];
        let after = own_memory().expect("own_memory");
        assert!(after.phys_footprint >= before.phys_footprint + (50 << 20), "before={before:?} after={after:?}");
        assert!(after.heap_used >= before.heap_used + (50 << 20), "before={before:?} after={after:?}");
        assert_eq!(held.iter().map(|b| *b as usize).sum::<usize>(), 64 << 20);
    }
}
