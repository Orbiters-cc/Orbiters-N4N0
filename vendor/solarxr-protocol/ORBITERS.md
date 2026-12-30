# solarxr_protocol, as Orbiters - N4N0 builds it

SlimeVR's messages (https://github.com/SlimeVR/SolarXR-Protocol, MIT OR Apache-2.0, by the SlimeVR contributors): the Rust their repository
generates, `protocol/rust`, at commit `f0d21836f4fe0fed419ba038a8fd6754925a680c`, which is the one SlimeVR-Server `v22.0.0-rc.7`
(`34c9d6ccd6f32c79af6da5405143f23c2aedaab7`) is built with. Nothing in it is changed.

**It belongs to that one server version.** The messages carry no version number: a server built with another commit is not refused, it is
misread. So the two move together. Take `protocol/rust` of the commit the new server names (its `solarxr-protocol` submodule), change
`MADE_FOR` in `crates/orbiters-slimevr/src/lib.rs`, and run that crate's `real_server` test against the new jar.
