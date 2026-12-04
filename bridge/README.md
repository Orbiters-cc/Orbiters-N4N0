# Orbiters - N4N0: the VRChat bridge

The add-on's program, its tests, its lab, its documentation, and the VR sandbox. A private repository of its own, checked out at
`bridge/` of the public one, whose crates it is built with (by path, as `contracts/` is).

- `orbiters-bridge/`: the program (`cargo build --manifest-path bridge/Cargo.toml --release`). The app starts it, over its standard input
  and output (`docs/addon.md` of the public repository); by itself it only answers `--bridge-lab` (the lab), and its own helpers
  (`--bridge-guard`, `--bridge-shot`).
- `orbiters-bridge/catalog/`: what the person reads of it, in the app's languages. What agents read is English.
- `docs/vrchat-bridge.md`: what it does, its rules, how it is tried. `docs/vr-sandbox.md`, `vr-sandbox/`: the SteamVR sandbox.
- `scripts/bridge-lab.mjs`: the whole of it against the fake VRChat, with MCP's official SDK.

## Checking it out and building it

1. Clone the public repository `Orbiters-cc/Orbiters-N4N0` and this one into its `bridge/` folder (the public `.gitignore` ignores it):
   `git clone https://github.com/Orbiters-cc/Orbiters-N4N0-Bridge bridge` from the public checkout, then `git -C bridge checkout <branch>`.
   This repository's branches hold the public tree too (it began as a mirror): only `bridge/` of it is this repository's own.
2. `cargo build --manifest-path bridge/Cargo.toml` (a debug build), `cargo test --manifest-path bridge/Cargo.toml -- --test-threads=6`
   (the program over the real wire, and everything behind the app's real front door against the fake VRChat), and the lab:
   `target/debug/orbiters-bridge --bridge-lab`. On the owner's PC, through the shared build queue (`deskbg.sh`), never `cargo` beside it.
3. The public crates it is built with are those of the checkout around it: build it against the public commit it will run beside.

## Trying a build of it in the app

The app starts only what is signed with a key it believes (`orbiters_addon::package::DEVELOPMENT_KEYS`, `PRODUCTION_KEYS`) and offered by
Orbiters to an account granted `n4n0-vrchat-bridge`. A development build of the app in the development environment believes the
development key (`~/.orbiters-release/bridge-addon-dev-signing-key.pem`, the owner's: used where it is, never copied):

1. Commit and push, tag the commit (`v<version>`: batch 1204 used `v1.0.0` and `v1.0.1`; push tags to this repository only, by
   refspec, never as local tags a `git push --tags` elsewhere could carry), build it in release from that very commit.
2. Sign: `node bridge/scripts/sign-release.mjs --env dev --key <dev key> --out <folder> --version <x.y.z> --sequence <n> --epoch <n>
   --tag <tag> --exe <target>/release/orbiters-bridge.exe --notices <THIRD-PARTY.txt> --commit <the tag's commit>` (a later one adds
   `--also <the folder of the release before>` so that its policy goes on allowing that one too, for apps not updated yet). Each
   release's policy needs a higher `--epoch` than the active one's (and each package a higher version and `--sequence`): the server
   refuses the next one otherwise ("Its policy is 1; the active one is 1").
3. A pre-release of this repository at that tag with every file of the folder (`gh release create <tag> --prerelease <folder>/*`).
4. On the development server (127.0.0.1:4100): `node scripts/publish-bridge-addon.mjs <tag> --env dev` (a dry check), then with
   `--publish` and an owner's session, then **Activate** in Admin, N4N0, VRChat bridge add-on. Without an owner's session on this
   computer, the server's own store code does the same inside `backend-dev` (batch 1204's `devpublish.js`).
5. The app: Settings, About, Development on, signed in with an account granted the feature (owners pass): within 5 minutes, or at
   once when Settings, Experimental is opened, it fetches, checks, installs and starts it, with the bridge's switch on. A test
   without the owner's own app is a sandboxed service: `orbiters-desktop.exe --hidden --sandbox <folder>` (its own port, its own files,
   no update, no agent's configuration touched; `docs/addon.md` of the public repository).

Without a key or a release, the tests here run the real program over the real wire (`tests/program.rs`), and everything behind the
app's real front door against the fake VRChat (`e2e.rs`, `flow_tests.rs`, `order_tests.rs`).

## A release

1. Its version is in `Cargo.toml`. The protocol it speaks is `orbiters_addon::wire::PROTOCOL` of the public commit it is built with.
2. `cargo build --release` for Windows x64; on a Mac a signed and notarised bundle with its own designated requirement (not made yet:
   `docs/mac-notes.md`).
3. The signed manifest and policy, with the owner's production key, offline (`scripts/sign-release.mjs --env prod`).
4. A release of this repository with those files, then the server's `scripts/publish-bridge-addon.mjs <tag> --env prod --publish`,
   then **Activate** in Admin (production). Policies last 90 days at most (`--days 90` is the most): renew before (`--packages-dir`).
   Production's epoch, sequence and version go on from its own last release, not from development's.
