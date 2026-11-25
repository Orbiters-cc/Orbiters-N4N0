# Orbiters - N4N0: the VRChat bridge

The add-on's program, its tests, its lab, its documentation, and the VR sandbox. A private repository of its own, checked out at
`bridge/` of the public one, whose crates it is built with (by path, as `contracts/` is).

- `orbiters-bridge/`: the program (`cargo build --manifest-path bridge/Cargo.toml --release`). The app starts it, over its standard input
  and output (`docs/addon.md` of the public repository); by itself it only answers `--bridge-lab` (the lab), and its own helpers
  (`--bridge-guard`, `--bridge-shot`).
- `orbiters-bridge/catalog/`: what the person reads of it, in the app's languages. What agents read is English.
- `docs/vrchat-bridge.md`: what it does, its rules, how it is tried. `docs/vr-sandbox.md`, `vr-sandbox/`: the SteamVR sandbox.
- `scripts/bridge-lab.mjs`: the whole of it against the fake VRChat, with MCP's official SDK.

## Trying a build of it in the app

The app starts only what was signed: a test needs a development key of the owner's in `DEVELOPMENT_KEYS` and a package signed with it.
Without one, the tests here run the real program over the real wire (`tests/program.rs`), and everything behind the app's real front
door against the fake VRChat (`e2e.rs`, `flow_tests.rs`, `order_tests.rs`).

## A release

1. Its version is in `Cargo.toml`. The protocol it speaks is `orbiters_addon::wire::PROTOCOL` of the public commit it is built with.
2. `cargo build --release` for Windows x64; on a Mac a signed and notarised bundle with its own designated requirement.
3. The signed manifest and policy (`CONTRACT.md` of the server's add-on routes), with the owner's key, offline.
4. The server's publishing route for its add-on; the GitHub release of this repository keeps the same files.
