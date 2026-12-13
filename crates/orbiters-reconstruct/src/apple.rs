//! What Apple's systems say about memory. A Mac's GPU has no memory of its own: its buffers, the keyframes and every
//! other program share the same RAM, and what one program takes comes off what the others have.

/// This computer's memory, bytes.
pub fn physical_memory() -> Option<u64> {
    orbiters_core::mac_memory::physical_memory()
}

/// Memory the system gives up without touching anything in use now, bytes: free, inactive and purgeable pages. It does
/// not count what compressing other programs' memory would free as well, so a run takes less than it could rather than
/// pushing them out. It leaves the compressor's own pages in, as Activity Monitor does: sysinfo's `available_memory`
/// subtracts them and said 0 with 4 GB of inactive pages on a 16 GB Mac that was compiling.
pub fn available_memory() -> Option<u64> {
    orbiters_core::mac_memory::available_memory()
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
}
