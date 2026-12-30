# solarxr_protocol, as Orbiters - N4N0 builds it

SlimeVR's messages (https://github.com/SlimeVR/SolarXR-Protocol, MIT OR Apache-2.0, by the SlimeVR contributors): the Rust their repository
generates, `protocol/rust`, at commit `f0d21836f4fe0fed419ba038a8fd6754925a680c`, which is the one SlimeVR-Server `v22.0.0-rc.7`
(`34c9d6ccd6f32c79af6da5405143f23c2aedaab7`) is built with. `cut.py` took from it the messages `crates/orbiters-slimevr` speaks and what
those are made of: 65 of 311 files. Nothing else is changed, and nothing by hand; the number of every message is still there, so one that was
left out is told apart and passed over. Run it again when the crate uses another message (it reads the crate's source to know).

**It belongs to that one server version.** The messages carry no version number: a server built with another commit is not refused, it is
misread. So the two move together. Run
`python3 vendor/solarxr-protocol/cut.py <folder>` with SolarXR-Protocol at the commit the new server names (its `solarxr-protocol`
submodule), name both commits above, change `MADE_FOR` in `crates/orbiters-slimevr/src/lib.rs`, and run that crate's `real_server` test against
the new jar. Look also at what `folder.rs` knows of the server's files (`config/*.kt`), and whether it starts programs of its own by now
(`docs/trackers.md`).
