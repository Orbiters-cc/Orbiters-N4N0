# iroh 1.5.0, as Orbiters - N4N0 builds it

The crate as published on crates.io (MIT OR Apache-2.0, by the iroh authors: https://github.com/n0-computer/iroh), with one change
(batch 1239), marked "Orbiters - N4N0": `handle_connection_close` in `src/socket/remote_map/remote_state.rs`.

iroh keeps one selected path for each device and forgets it only when no connection to the device is left. When a device's link died
and was made again on another port, the other device let its new connection in and closed the old one, and the dead address stayed
selected: every new dial was sent there alone and failed (15 s and more were measured), and the connection that worked showed no
selected path until a hole punch, 5 s apart, happened to open another. Now a path that no open connection has is dropped when a
connection closes, and one is selected among those that are left.

The test: `a_device_whose_link_died_is_let_in_again_at_once` in `crates/orbiters-link/tests/dead_worker.rs`.

To update iroh: look whether the new version still needs this (iroh 1.7 is said to change it), take its crate from the registry, apply the
change again if so, and keep this file; else remove the folder and its line in the workspace's `Cargo.toml`.
