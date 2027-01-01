# if-addrs 0.15.0, as Orbiters - N4N0 builds it

The crate as published on crates.io (MIT OR BSD-3-Clause, by MaidSafe and messense: https://github.com/messense/if-addrs), with one change, marked
"Orbiters - N4N0" (batch 1328), in `src/windows.rs`: memory Windows refuses for the list of this computer's addresses is an error, never a panic.

Upstream panics there ("Failed to allocate buffer in get_if_addrs()"). On a computer whose memory was full that was the thread of `mdns-sd`, which
asks for this list as it runs. A panic takes the thread's stack down, which needs a page of the stack Windows has none left to give for:
the whole app ended, as a "stack overflow" (production, 2027-01-01). The memory is asked for again for a second first; an error is then an empty list
for `mdns-sd`, until its next look, and no list for who else asks.

The test: `crates/orbiters-core/src/diagnostics/ended.rs`, `no_memory_for_the_addresses_ends_nothing`.

To update it: take the new version's crate from the registry, apply the same change, and keep this file.
