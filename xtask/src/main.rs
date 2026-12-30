//! Orbiters - N4N0's release tooling, run as `cargo xtask <command>` (an alias in `.cargo/config.toml`). Releases are
//! built on this computer, not on GitHub's runners, and published on orbiters.cc, where installed apps find them
//! within hours (at once when the person looks in Settings):
//!
//! ```text
//! cargo xtask keygen          once: the release key (its public half goes in the repository)
//! cargo xtask bump 0.2.0      the workspace's version; commit and push it
//! cargo xtask release         build, sign, pack, publish, tag, and the GitHub release
//! ```
//!
//! `release` names the commit it releases and checks it (clean, pushed, on main, its version not released yet), runs
//! `dist` (the programs built in release and signed with Azure Artifact Signing, the setup with them inside, signed
//! too, and the signed release file: `target/dist/<version>/`), tags that commit `desktop-v<version>`, then `publish`
//! (uploaded to orbiters.cc over SSH, the release file last: installed apps see the new version only once its setup is
//! there), and makes the tag's release on GitHub with the setup attached (`github`). `--unsigned` releases before Authenticode
//! signing is set up: on GitHub only, since installed apps update only to signed releases. `dist`, `publish` and
//! `github` also run on their own (`publish` or `github` again after a cut upload). See docs/releasing.md.

// What every file of Orbiters - N4N0 says of itself (its version resource): `dist` checks the files against it.
#[path = "../../crates/build_resources.rs"]
mod build_resources;
// Where the setup keeps its payload, the setup's own reader: `dist` appends by it, `check-dist` finds it with it.
#[path = "../../crates/orbiters-setup/src/overlay.rs"]
mod overlay;
// The speech models the app downloads, pinned: `check-models` (and every release) checks Orbiters' copies against them.
#[path = "../../crates/orbiters-core/src/voice_pins.rs"]
#[allow(dead_code)]
mod voice_pins;
mod commit;
mod dist;
mod feed_policy;
mod models;
mod private;
mod simulate;
mod symbols;
mod licenses;
mod macos;
mod pe;
mod publish;

use anyhow::Context as _;
use base64::Engine as _;
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::process::Command;

const HELP: &str = "\
cargo xtask <command>

  keygen [--force]             a new release key: the private half in ~/.orbiters-release, the public half in
                               crates/orbiters-update/update-key.pub (commit it)
  sign-trackers <file>         signs a list of what SlimeVR's server needs (crates/orbiters-slimevr/parts.json with a higher
                               `number`) with the release key, into slimevr-parts.json beside it: to be uploaded where
                               installed apps look for one (docs/trackers.md)
  bump <version>               sets the workspace's version (Cargo.toml, Cargo.lock)
  bump --nightly                the next nightly build's version (0.3.2-nightly.1 after 0.3.1, then nightly.2 ...;
                               after 0.3.13-dev.67, 0.3.13-nightly.68). --dev is the same
  dist [--unsigned] [--notes <file>] [--channel <name>] [--programs <folder>] [--dev]
                               builds, signs and packs target/dist/<version>/: the setup and the signed release
                               (--programs: packs the programs already built there instead, a test build;
                               --dev: compiled as development builds are, much faster to build, and only
                               for a development version)
  publish [--channel <name>] [--force] [--dev | --to <folder>]
                               uploads target/dist/<version>/ to orbiters.cc and makes it the channel's release
                               (--dev: copies it to the development environment's feed on this computer; --to: writes
                               the feed files in <folder>, as the server holds them, and reads them back: a dry run)
  release [--notes <file>] [--channel <name>] [--unsigned]
                               names and checks the commit, then dist, the desktop-v<version> tag, publish and the
                               GitHub release with the setup (--unsigned: no Authenticode signature yet)
  release --dev [--notes <file>] [--reuse-dist] [--expect-commit <sha>]
                               a development build (bump --dev first, committed): pushes the commit, then dist --dev,
                               the tag, publish --dev and a GitHub pre-release. Installed apps switched to the
                               development environment update to it. From a worktree on no branch too, once origin has
                               the commit (--reuse-dist: puts out the setup `dist --dev --unsigned --notes <file>` made
                               of this very commit already, built while the tests ran, instead of building it again; a
                               setup there of another commit is a refusal, never a new build of untested code;
                               --expect-commit: refuses unless HEAD is that commit, the one the tests ran on)
  release --nightly [--notes <file>] [--reuse-dist] [--unsigned] [--server-behind] [--expect-commit <sha>]
                               a nightly build on orbiters.cc (bump --nightly first, committed): as release --dev, but
                               published to production's nightly.json, after checking that production's server already
                               runs the server's main (--server-behind: publish anyway, when every route this build
                               needs that production lacks reads a 404 as not available yet)
  channels [--default <nightly|stable>] [--withdraw <version> [--back-to <version> --channel <name>]] [--restore <version>] [--to <folder>]
                               the feed's signed channel policy: the channel of installs that chose none, and the kill
                               switch (no install takes a withdrawn version; --back-to puts the good build's release file
                               back and names it, for this platform, as the build installs on the withdrawn one go back
                               to; without it they wait for a fixed build). Each change raises its serial, below which
                               no install goes. Without options: what it says now
  promote <nightly version>    checks a nightly may become the next stable (out on nightly, not withdrawn) and says how
  old-installs --dev | --to <folder>
                     Where the feed's stable.json names no stable version yet (the development feed: 0.3.13-dev.68), writes its
                     newest nightly there too, signed for stable: builds from before channels read stable.json alone. Done by
                     every nightly publish on such a feed; nothing once a stable version is there; never production.
  simulate --running <version> [--channel <name>] [--format <n>] [--to <folder> | --dev]
           [--staged <version> [--purpose update|rollback|stable]] [--expect <outcome>] [--expect-staged <installed|dropped>]
                               what an install of that version would do with the feed (read-only, decided by the app's
                               own functions, every file checked with the release key); --expect fails on another outcome
  check-dist [--channel <name>] [--keep <folder>]
                               checks target/dist/<version>/ as an installed app checks an update (the release file's
                               signature, the setup's size and SHA-256), then unpacks the setup's payload with the
                               setup's own code into a temporary folder (--keep: into <folder>, a new or empty one,
                               kept; a folder holding anything is refused): nothing is installed, no registry or
                               install folder is touched
  preflight --nightly [--server-behind] | --dev
                               what a release of that kind checks before anything changes, alone: the speech models'
                               copies where that release's installs read them, the feed read with the release key, and
                               (nightly) production's server on the server's main. The release scripts run it before
                               their merge and version bump
  check-models [--dev]         Orbiters' copies of the speech models (orbiters.cc's, or the development server's) against
                               their pins (docs/voice-models.md); warns when the publisher's files drifted. Every
                               release runs it first and stops when a copy is not the pinned file
  symbolize <version> <program> <offset>… [--commit <sha>]
                               the function at an address of a crash report (orbiters-desktop.exe+0x77214C1), from what
                               `dist` kept in ~/.orbiters-release/symbols (private, on this computer alone)
  github [--notes <file>] [--unsigned]
                               the GitHub release of target/dist/<version>/'s setup (its tag pushed already)

Settings: ~/.orbiters-release/config.json, or the environment (docs/releasing.md).";

/// Where the release settings and the private key live: `~/.orbiters-release`, outside every repository.
pub fn release_home() -> PathBuf {
    dirs::home_dir().unwrap_or_else(std::env::temp_dir).join(".orbiters-release")
}

/// The release settings: `~/.orbiters-release/config.json`, each overridden by its environment variable.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Config {
    /// The release key's private half (`ORBITERS_UPDATE_KEY`; `~/.orbiters-release/update-signing-key`).
    pub update_key: Option<PathBuf>,
    /// signtool.exe (`ORBITERS_SIGNTOOL`; the newest in the Windows SDK otherwise).
    pub signtool: Option<PathBuf>,
    /// Azure Artifact Signing's signtool plug-in, `Azure.CodeSigning.Dlib.dll`, x64 (`ORBITERS_SIGNING_DLIB`).
    pub signing_dlib: Option<PathBuf>,
    /// Its account: `{"Endpoint", "CodeSigningAccountName", "CertificateProfileName"}` (`ORBITERS_SIGNING_METADATA`).
    pub signing_metadata: Option<PathBuf>,
    /// The timestamp server (`ORBITERS_TIMESTAMP_URL`; Microsoft's for Artifact Signing).
    pub timestamp_url: Option<String>,
    /// `vcruntime140.dll` to ship beside the programs (`ORBITERS_VCRUNTIME`; Visual Studio's redistributable).
    pub vcruntime: Option<PathBuf>,
    /// Where releases are uploaded: an SSH destination (`ORBITERS_RELEASE_HOST`; `blackorbit@orbiters`, Tailscale).
    pub host: Option<String>,
    /// The folder there that orbiters.cc serves as `/downloads/desktop` (`ORBITERS_RELEASE_DIR`).
    pub remote_dir: Option<String>,
    /// Where the setup is built with the C runtime inside (`ORBITERS_SETUP_TARGET_DIR`; the target folder).
    pub setup_target_dir: Option<PathBuf>,
    /// The development environment's feed folder (`ORBITERS_DEV_DOWNLOADS`; the server repository's
    /// `docker-data/downloads/desktop` beside this one's main checkout), served by the development server at
    /// `orbiters_update::DEVELOPMENT_FEED`.
    pub dev_dir: Option<PathBuf>,
    /// The Mac: the identity to sign with, `-` for ad hoc (`ORBITERS_MACOS_IDENTITY`; the best one the keychain has).
    pub macos_identity: Option<String>,
    /// The Mac: the `xcrun notarytool store-credentials` profile that notarizes Developer ID builds
    /// (`ORBITERS_MACOS_NOTARY_PROFILE`; none: they are not notarized).
    pub macos_notary_profile: Option<String>,
}

impl Config {
    pub fn load() -> anyhow::Result<Self> {
        let file = release_home().join("config.json");
        let mut config: Config = match std::fs::read(&file) {
            Ok(bytes) => serde_json::from_slice(&bytes).with_context(|| format!("{}", file.display()))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Config::default(),
            Err(e) => return Err(e).with_context(|| format!("{}", file.display())),
        };
        let env = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty());
        let path = |name: &str| env(name).map(PathBuf::from);
        let text = |name: &str| env(name).map(|v| v.to_string_lossy().into_owned());
        config.update_key = path("ORBITERS_UPDATE_KEY").or(config.update_key);
        config.signtool = path("ORBITERS_SIGNTOOL").or(config.signtool);
        config.signing_dlib = path("ORBITERS_SIGNING_DLIB").or(config.signing_dlib);
        config.signing_metadata = path("ORBITERS_SIGNING_METADATA").or(config.signing_metadata);
        config.timestamp_url = text("ORBITERS_TIMESTAMP_URL").or(config.timestamp_url);
        config.vcruntime = path("ORBITERS_VCRUNTIME").or(config.vcruntime);
        config.host = text("ORBITERS_RELEASE_HOST").or(config.host);
        config.remote_dir = text("ORBITERS_RELEASE_DIR").or(config.remote_dir);
        config.setup_target_dir = path("ORBITERS_SETUP_TARGET_DIR").or(config.setup_target_dir);
        config.dev_dir = path("ORBITERS_DEV_DOWNLOADS").or(config.dev_dir);
        config.macos_identity = text("ORBITERS_MACOS_IDENTITY").or(config.macos_identity);
        config.macos_notary_profile = text("ORBITERS_MACOS_NOTARY_PROFILE").or(config.macos_notary_profile);
        Ok(config)
    }

    /// The development environment's feed: the configured folder, or the server's beside this repository's main checkout
    /// (wherever the worktree a release is made from is). None on a Mac that has no server, whose builds go on GitHub only;
    /// elsewhere a feed that is not there is an error, never a folder made where nothing serves it.
    pub fn dev_feed(&self) -> anyhow::Result<Option<PathBuf>> {
        dev_feed(self.dev_dir.as_deref(), &root(), cfg!(target_os = "macos"))
    }

    pub fn key_path(&self) -> PathBuf {
        self.update_key.clone().unwrap_or_else(|| release_home().join("update-signing-key"))
    }

    pub fn host(&self) -> String {
        self.host.clone().unwrap_or_else(|| "blackorbit@orbiters".into())
    }

    pub fn remote_dir(&self) -> String {
        self.remote_dir.clone().unwrap_or_else(|| "/home/blackorbit/Orbiters/server/docker-data/downloads/desktop".into()).trim_end_matches('/').to_string()
    }
}

fn dev_feed(configured: Option<&Path>, root: &Path, may_lack: bool) -> anyhow::Result<Option<PathBuf>> {
    let (feed, server) = match configured {
        Some(feed) => (feed.to_path_buf(), feed.to_path_buf()),
        None => {
            let checkout = commit::main_checkout(root).unwrap_or_else(|| root.to_path_buf());
            let server = checkout.parent().unwrap_or(&checkout).join("server");
            (server.join("docker-data").join("downloads").join("desktop"), server)
        }
    };
    if server.is_dir() {
        return Ok(Some(feed));
    }
    anyhow::ensure!(may_lack && configured.is_none(), "no development feed at {}: set dev_dir in ~/.orbiters-release/config.json, or ORBITERS_DEV_DOWNLOADS", feed.display());
    Ok(None)
}

/// How a release's programs are compiled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profile {
    /// The root Cargo.toml's release profile as it stands: thin LTO over one codegen unit a crate. What people install.
    Stable,
    /// The dev-release profile, for the builds Enzo tries (`release --dev`): the same optimisation level without the
    /// two settings that make a build slow. One codegen unit compiles each crate on a single core, and thin LTO
    /// optimises every dependency again at the link of each of the five programs and of the setup, at every version
    /// bump. Without them a crate's code is generated on many cores and a link is only a link. The programs come out
    /// larger and at most a few percent slower (the reconstruction's time is the GPU's: the lab's "process speed"
    /// report put every compiler setting together at about 1 % of a run).
    ///
    /// Our own crates, which almost every release compiles again (the i18n catalog changes in most of them, and every
    /// program takes it), get 256 codegen units; the dependencies, which it never compiles again, keep 16
    /// (`package."*"` names every package outside the workspace, and their compiled files stay the ones of before).
    /// orbiters-desktop alone is most of every development build, and more units let its code generation use more of
    /// the cores (RELEASE-SPEED.md, batch-1203, the same change of the catalog: 380-405 s for the five programs with
    /// 16, 353-374 s with 256, orbiters-desktop 325 s then 291 s). `CARGO_INCREMENTAL=1` takes it to 290-335 s, for
    /// about 9 GB of incremental cache in the target: whoever runs the build chooses (cargo's variable is passed on).
    ///
    /// It is the release profile with those two settings replaced on cargo's command line, not a
    /// `[profile.dev-release]` of its own in Cargo.toml. A named profile builds into `target/dev-release`, and
    /// sherpa-onnx-sys's build script copies its DLLs into the folder named after cargo's `PROFILE`, which says
    /// `release` for every profile that inherits it: it finds no such folder above its output and the build stops, or
    /// it finds an older `target/release` and the setup packs whatever lies there. This way everything stays where
    /// `dist` and every script look for it, `target/release`, and cargo keeps both sets of compiled dependencies there
    /// side by side (their file names carry a hash of the settings), so a stable release after development builds
    /// compiles nothing again but what changed.
    Dev,
}

impl Profile {
    /// What `cargo build --release` takes on top for this profile.
    pub fn cargo_args(self) -> &'static [&'static str] {
        match self {
            Profile::Stable => &[],
            Profile::Dev => &[
                "--config",
                "profile.release.lto=false",
                "--config",
                "profile.release.codegen-units=256",
                "--config",
                r#"profile.release.package."*".codegen-units=16"#,
            ],
        }
    }

    /// From a command's arguments: `--dev` asks for the development builds' profile.
    fn of(args: &[String]) -> Self {
        if flag(args, "--dev") || flag(args, "--nightly") {
            Profile::Dev
        } else {
            Profile::Stable
        }
    }

    /// This profile for a build of `version`, or why not: only a development version (`0.3.6-dev.2`) is built as
    /// development builds are. `dist` signs a release file for whatever it builds, in the same `dist/<version>` folder
    /// for both profiles, and `publish` checks the version, the hash and the signature, not how the programs were
    /// compiled: `dist --dev` on a stable version, then `publish`, would have put development-built programs out as
    /// the stable release. Asked before anything is built, and again where the build is made.
    pub fn for_version(self, version: &str) -> anyhow::Result<Self> {
        anyhow::ensure!(
            self == Profile::Stable || is_development(version),
            "{version} is not a development version: --dev compiles the programs as development builds are, and a stable \
             version's setup is only ever made with the full profile (cargo xtask bump --dev first, or leave --dev out)"
        );
        Ok(self)
    }
}

/// Whether `version` is a development build's: a version whose pre-release part is `dev.<number>`, as
/// [`next_dev_version`] writes it (`0.3.6-dev.2`). Read from the parsed version, never from its text: `1.0.0+build-dev.1`
/// holds `-dev.` in its build metadata and is the stable 1.0.0, and looking for the text let it be built, and released,
/// as a development build.
pub fn is_development(version: &str) -> bool {
    // Nightly builds are the development builds made public (CHANNELS.md): `-nightly.N`, and the `-dev.N` of before.
    orbiters_update::channels::is_nightly_version(version)
}

/// The repository's root (this crate's parent): of the checkout `cargo xtask` was run in, which `cargo run` says. Where this
/// program was compiled is another one's when several share a target folder, and what is released must be this one's.
pub fn root() -> PathBuf {
    let xtask = std::env::var_os("CARGO_MANIFEST_DIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")));
    xtask.parent().expect("xtask sits in the repository").to_path_buf()
}

/// Cargo's target folder: `CARGO_TARGET_DIR`, or the repository's `target`.
pub fn target_dir() -> PathBuf {
    std::env::var_os("CARGO_TARGET_DIR").filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(|| root().join("target"))
}

/// The release's version: `ORBITERS_VERSION` under `[env]` in `.cargo/config.toml`, which every program is built with
/// (`orbiters-version` says why). A development bump changes it alone; a stable one also `[workspace.package] version`.
///
/// It is the newer of that value and the crates' version, never older than either: on 2026-11-16 the merge that brought
/// this scheme carried a config written at 0.3.5 onto a main whose crates were at 0.3.6-dev.7, and `bump --dev`
/// continued from 0.3.5 to 0.3.6-dev.1, below the release already out.
pub fn release_version() -> anyhow::Result<String> {
    let config = std::fs::read_to_string(root().join(".cargo").join("config.toml"))?;
    let crates = std::fs::read_to_string(root().join("Cargo.toml"))?;
    current_version(&config, &crates)
}

/// The release's version from the texts of `.cargo/config.toml` and the root `Cargo.toml`: the newer of the two.
fn current_version(config: &str, cargo_toml: &str) -> anyhow::Result<String> {
    let env = env_version_line(config).map(|(_, v)| v).context("no ORBITERS_VERSION under [env] in .cargo/config.toml")?;
    let crates = version_line(cargo_toml).map(|(_, v)| v).context("no version under [workspace.package] in Cargo.toml")?;
    Ok(if orbiters_update::is_newer(&crates, &env) { crates } else { env })
}

/// `text` (`.cargo/config.toml`) with `ORBITERS_VERSION` set to `version`.
fn with_release_version(text: &str, version: &str) -> anyhow::Result<String> {
    let (line, _) = env_version_line(text).context("no ORBITERS_VERSION under [env] in .cargo/config.toml")?;
    let mut lines: Vec<String> = text.lines().map(String::from).collect();
    lines[line] = format!("ORBITERS_VERSION = \"{version}\"");
    Ok(lines.join("\n") + "\n")
}

/// `text` (the root `Cargo.toml`) with `[workspace.package] version` set to `version`.
fn with_crate_version(text: &str, version: &str) -> anyhow::Result<String> {
    let (line, _) = version_line(text).context("no version under [workspace.package] in Cargo.toml")?;
    let mut lines: Vec<String> = text.lines().map(String::from).collect();
    lines[line] = format!("version = \"{version}\"");
    Ok(lines.join("\n") + "\n")
}

/// The crates' own version (`[workspace.package] version` in the root Cargo.toml): the last stable release's.
pub fn crate_version() -> anyhow::Result<String> {
    let text = std::fs::read_to_string(root().join("Cargo.toml"))?;
    version_line(&text).map(|(_, v)| v).context("no version under [workspace.package] in Cargo.toml")
}

/// A stable release's programs carry its version as crates too; only development versions live in the config alone.
pub fn ensure_versions_agree(version: &str) -> anyhow::Result<()> {
    if !is_development(version) {
        let crates = crate_version()?;
        anyhow::ensure!(crates == version, "the release is {version} but the crates are {crates}: cargo xtask bump {version}");
    }
    Ok(())
}

/// The line index and value of `ORBITERS_VERSION = "…"` under `[env]`.
fn env_version_line(toml: &str) -> Option<(usize, String)> {
    let mut inside = false;
    for (i, line) in toml.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            inside = trimmed == "[env]";
        } else if inside {
            if let Some(rest) = trimmed.strip_prefix("ORBITERS_VERSION") {
                let value = rest.trim_start().strip_prefix('=')?.trim().trim_matches('"');
                return Some((i, value.to_string()));
            }
        }
    }
    None
}

/// The line index and value of `version = "…"` under `[workspace.package]`.
fn version_line(toml: &str) -> Option<(usize, String)> {
    let mut inside = false;
    for (i, line) in toml.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            inside = trimmed == "[workspace.package]";
        } else if inside {
            if let Some(rest) = trimmed.strip_prefix("version") {
                let value = rest.trim_start().strip_prefix('=')?.trim().trim_matches('"');
                return Some((i, value.to_string()));
            }
        }
    }
    None
}

/// A command, shown before it runs; an error when it fails.
pub fn run(cmd: &mut Command) -> anyhow::Result<()> {
    println!("> {}", shown(cmd));
    let status = cmd.status().with_context(|| format!("{} could not start", cmd.get_program().to_string_lossy()))?;
    anyhow::ensure!(status.success(), "{} failed ({status})", shown(cmd));
    Ok(())
}

/// A command's output; an error when it fails.
pub fn output(cmd: &mut Command) -> anyhow::Result<String> {
    let out = cmd.output().with_context(|| format!("{} could not start", cmd.get_program().to_string_lossy()))?;
    anyhow::ensure!(out.status.success(), "{} failed: {}", shown(cmd), String::from_utf8_lossy(&out.stderr).trim());
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn shown(cmd: &Command) -> String {
    std::iter::once(cmd.get_program()).chain(cmd.get_args()).map(|a| a.to_string_lossy().into_owned()).collect::<Vec<_>>().join(" ")
}

pub fn cargo() -> Command {
    let mut cmd = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    cmd.current_dir(root());
    // `cargo xtask` is `cargo run`, which gives this program its own package's variables (CARGO_PKG_VERSION_PRE is the
    // version being released). A cargo started from here passed them on to every build script, and ring's watches
    // CARGO_MANIFEST_DIR, CARGO_PKG_NAME and CARGO_PKG_VERSION_*: each version bump, and each switch between a build made
    // here and one made by hand, ran it again and recompiled ring and the 42 crates above it (rustls, reqwest, webrtc,
    // sherpa-onnx's users...). Cargo sets them anew for each package it builds; nothing needs ours.
    for (key, _) in std::env::vars_os() {
        if key.to_str().is_some_and(inherited_from_cargo_run) {
            cmd.env_remove(&key);
        }
    }
    cmd
}

/// Whether `name` is one of the variables `cargo run` sets for the program it runs, rather than one of cargo's settings
/// (CARGO, CARGO_HOME, CARGO_TARGET_DIR, CARGO_INCREMENTAL, CARGO_BUILD_*... are kept).
fn inherited_from_cargo_run(name: &str) -> bool {
    name.starts_with("CARGO_PKG_")
        || name.starts_with("CARGO_BIN_")
        || matches!(name, "CARGO_MANIFEST_DIR" | "CARGO_MANIFEST_PATH" | "CARGO_MANIFEST_LINKS" | "CARGO_CRATE_NAME" | "CARGO_PRIMARY_PACKAGE")
}

/// Installed apps take it only if it reads as their own list does, and its number is higher.
fn sign_trackers(config: &Config, file: &Path) -> anyhow::Result<()> {
    let text = std::fs::read_to_string(file).with_context(|| file.display().to_string())?;
    let list: serde_json::Value = serde_json::from_str(&text).context("not JSON")?;
    anyhow::ensure!(list["what"] == "n4n0-slimevr-parts", "not a list of what SlimeVR's server needs");
    let to = file.with_file_name("slimevr-parts.json");
    anyhow::ensure!(to != file, "the signed one is called slimevr-parts.json: give the list another name");
    std::fs::write(&to, serde_json::to_vec_pretty(&orbiters_update::SignedRelease::sign_text(&text, &private_key(config)?)?)?)?;
    println!("{} (number {})", to.display(), list["number"]);
    Ok(())
}

/// The release key's private half (PKCS#8), checked against the public half the apps are built with: a release they
/// would refuse is never made.
pub fn private_key(config: &Config) -> anyhow::Result<Vec<u8>> {
    let path = config.key_path();
    let text = std::fs::read_to_string(&path).with_context(|| format!("no release key at {} (cargo xtask keygen, or ORBITERS_UPDATE_KEY)", path.display()))?;
    let line = text.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with('#')).context("the release key file holds no key")?;
    let key = base64::engine::general_purpose::STANDARD.decode(line).context("the release key is not Base64")?;
    let public = orbiters_update::public_key_of(&key)?;
    anyhow::ensure!(
        Some(public) == orbiters_update::public_key(),
        "the release key at {} is not the one crates/orbiters-update/update-key.pub names: installed apps would refuse its releases",
        path.display()
    );
    Ok(key)
}

/// Whether `--name` is among the arguments.
fn flag(args: &[String], name: &str) -> bool {
    args.iter().any(|a| a == name)
}

/// The value after `--name`.
fn value(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

/// Refuses, before anything is read or written, an option `command` does not know, one given twice, and one of `valued`
/// without its value (review CH-07: `--to` without its folder, or a misspelt one, must never fall back to production).
/// `cargo xtask old-installs`: [`publish::carry_old_installs`] on the development feed or a folder, never production.
fn old_installs(rest: &[String]) -> anyhow::Result<()> {
    let config = Config::load()?;
    let folder = match value(rest, "--to") {
        Some(folder) => PathBuf::from(folder),
        None if flag(rest, "--dev") => config.dev_feed()?.context("this computer has no development feed")?,
        None => anyhow::bail!("old-installs --dev or --to <folder>: production's stable.json is the stable bridge's, never this"),
    };
    match publish::carry_old_installs(&folder, &private_key(&config)?)? {
        Some(note) => println!("{note}"),
        None => println!("Nothing to write in {}: its stable.json names a stable version, or nothing older than its nightly.", folder.display()),
    }
    Ok(())
}

const PUBLISH_FLAGS: &[&str] = &["--force", "--dev", "--nightly"];
const PUBLISH_VALUED: &[&str] = &["--to", "--channel"];
const CHANNELS_VALUED: &[&str] = &["--default", "--withdraw", "--restore", "--back-to", "--channel", "--to"];

fn strict(args: &[String], flags: &[&str], valued: &[&str]) -> anyhow::Result<()> {
    let mut seen = std::collections::BTreeSet::new();
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if valued.contains(&a) {
            let v = args.get(i + 1).filter(|v| !v.starts_with("--"));
            anyhow::ensure!(v.is_some(), "{a} needs a value");
            i += 1;
        } else if a.starts_with("--") {
            anyhow::ensure!(flags.contains(&a), "{a}: no such option here");
        }
        if a.starts_with("--") {
            anyhow::ensure!(seen.insert(a), "{a} is given twice");
        }
        i += 1;
    }
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(e) = run_command(&args) {
        eprintln!("\nerror: {e:#}");
        std::process::exit(1);
    }
}

fn run_command(args: &[String]) -> anyhow::Result<()> {
    // What is published is what xtask checks against (the version before, the one served back): the newest nightly, not
    // the one the website may hold installs on (Admin → N4N0, "Nightly offered to users").
    orbiters_update::set_every_nightly(true);
    command(args, &release_version)
}

/// A command, on the workspace whose version `version` reads.
fn command(args: &[String], version: &dyn Fn() -> anyhow::Result<String>) -> anyhow::Result<()> {
    let rest = args.get(1..).unwrap_or_default();
    // A nightly build's channel is nightly (in production's feed and in the development environment's alike).
    let nightly = flag(rest, "--dev") || flag(rest, "--nightly");
    let default_channel = if nightly { orbiters_update::channels::NIGHTLY } else { orbiters_update::STABLE };
    let channel = value(rest, "--channel").unwrap_or_else(|| default_channel.into());
    let notes = || -> anyhow::Result<String> {
        match value(rest, "--notes") {
            Some(file) => Ok(notes_file(Path::new(&file))?),
            None => Ok(String::new()),
        }
    };
    match args.first().map(String::as_str) {
        Some("keygen") => keygen(&Config::load()?, flag(rest, "--force")),
        Some("sign-trackers") => sign_trackers(&Config::load()?, Path::new(rest.first().context("cargo xtask sign-trackers <file>")?)),
        Some("bump") if flag(rest, "--dev") || flag(rest, "--nightly") => bump(&next_dev_version(&release_version()?, newest_stable().as_deref())?),
        Some("bump") => bump(rest.first().context("cargo xtask bump <version>")?),
        Some("dist") if flag(rest, "--build-only") => dist::build_only(&Config::load()?, Profile::of(rest).for_version(&version()?)?),
        Some("dist") => {
            // On Windows and on a Mac alike, before a setting is read or a program built.
            let profile = Profile::of(rest).for_version(&version()?)?;
            let programs = value(rest, "--programs").map(PathBuf::from);
            let config = Config::load()?;
            // Not a release: what is in the checkout is built, and what it holds beside its commit is said in the release file.
            let source = commit::Source::any(root())?;
            make(&config, &source, flag(rest, "--unsigned"), &channel, notes()?, programs, profile).map(drop)
        }
        Some("publish") if strict(rest, PUBLISH_FLAGS, PUBLISH_VALUED).is_err() => strict(rest, PUBLISH_FLAGS, PUBLISH_VALUED),
        Some("publish") if value(rest, "--to").is_some() => {
            publish::publish_to(&PathBuf::from(value(rest, "--to").unwrap_or_default()), &release_version()?, &channel, flag(rest, "--force"))
        }
        Some("publish") if flag(rest, "--dev") => publish::publish_dev(&Config::load()?, &release_version()?, &channel, flag(rest, "--force"))?.served(),
        Some("publish") => publish::publish(&Config::load()?, &release_version()?, &channel, flag(rest, "--force"))?.served(),
        Some("release") if flag(rest, "--allow-dirty") => {
            anyhow::bail!("a release is a commit: there is no --allow-dirty (cargo xtask dist builds what is not committed)")
        }
        Some("release") if rest.iter().any(|a| a == "--expect-commit") && value(rest, "--expect-commit").is_none_or(|v| v.starts_with("--")) => {
            anyhow::bail!("--expect-commit needs the commit the tests ran on")
        }
        Some("release") if flag(rest, "--dev") => {
            release_dev(&Config::load()?, &Run { channel: &channel, notes: notes()?, resume: resume_of(rest), expect: value(rest, "--expect-commit") }, flag(rest, "--reuse-dist"))
        }
        Some("release") if flag(rest, "--nightly") => release_nightly(
            &Config::load()?,
            &Run { channel: orbiters_update::channels::NIGHTLY, notes: notes()?, resume: resume_of(rest), expect: value(rest, "--expect-commit") },
            flag(rest, "--reuse-dist"),
            flag(rest, "--unsigned"),
            flag(rest, "--server-behind"),
        ),
        Some("preflight") => strict(rest, &["--nightly", "--dev", "--server-behind"], &[]).and_then(|()| preflight(&Config::load()?, rest)),
        Some("channels") => strict(rest, &[], CHANNELS_VALUED).and_then(|()| feed_policy::run(
            &Config::load()?,
            &feed_policy::Asked {
                default: value(rest, "--default"),
                withdraw: value(rest, "--withdraw"),
                restore: value(rest, "--restore"),
                back_to: value(rest, "--back-to"),
                channel: value(rest, "--channel"),
                to: value(rest, "--to").map(PathBuf::from),
            },
        )),
        Some("simulate") => strict(rest, simulate::FLAGS, simulate::VALUED).and_then(|()| simulate::run(rest)),
        Some("old-installs") => strict(rest, &["--dev"], &["--to"]).and_then(|()| old_installs(rest)),
        Some("promote") => promote(rest.first().context("cargo xtask promote <nightly version>")?),
        Some("release") => release(&Config::load()?, &Run { channel: &channel, notes: notes()?, resume: resume_of(rest), expect: value(rest, "--expect-commit") }, flag(rest, "--unsigned")),
        Some("github") => publish::github(&release_version()?, &notes()?, flag(rest, "--unsigned")),
        Some("check-dist") => check_dist(&release_version()?, &channel, value(rest, "--keep").map(PathBuf::from)),
        Some("symbolize") => symbols::symbolize(rest),
        Some("check-models") => models::check(flag(rest, "--dev")).map(drop),
        _ => {
            println!("{HELP}");
            Ok(())
        }
    }
}

/// A new release key. Its private half signs releases; its public half, built into every app, is what they trust.
fn keygen(config: &Config, force: bool) -> anyhow::Result<()> {
    let path = config.key_path();
    anyhow::ensure!(
        force || !path.exists(),
        "a release key exists at {}: a new one would stop every installed app from trusting new releases (--force to replace it anyway)",
        path.display()
    );
    let (private, public) = orbiters_update::generate_key()?;
    let b64 = base64::engine::general_purpose::STANDARD;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(
        &path,
        format!(
            "# Orbiters desktop's release key, private half (Ed25519, PKCS#8, Base64). Whoever has it can publish updates every\n\
             # installed Orbiters desktop installs: keep it off every repository and server, with a copy offline.\n{}\n",
            b64.encode(&private)
        ),
    )?;
    let public_file = root().join("crates").join("orbiters-update").join("update-key.pub");
    std::fs::write(
        &public_file,
        format!(
            "# The public half of Orbiters desktop's release key (Ed25519, Base64), written by `cargo xtask keygen`. Releases are\n\
             # signed with the private half, which stays off this repository and off the server.\n{}\n",
            b64.encode(public)
        ),
    )?;
    println!(
        "Private half: {}\n  Keep a copy offline (a password manager). Lost, no installed app updates again; leaked, anyone can update them.",
        path.display()
    );
    println!("Public half: {}\n  Commit it: apps built from then on trust releases signed with this key.", public_file.display());
    Ok(())
}

/// Sets the workspace's version, which every program and the release carry.
fn bump(version: &str) -> anyhow::Result<()> {
    let version = version.trim_start_matches('v');
    anyhow::ensure!(orbiters_update::is_newer(version, &release_version()?), "{version} is not after the current version, {}", release_version()?);
    if let (true, Some(stable)) = (orbiters_update::channels::is_nightly_version(version), newest_stable()) {
        anyhow::ensure!(orbiters_update::is_newer(version, &stable), "{version} is not after the stable {stable}: no nightly install would take it (cargo xtask bump --nightly)");
    }
    let config = root().join(".cargo").join("config.toml");
    std::fs::write(&config, with_release_version(&std::fs::read_to_string(&config)?, version)?)?;
    if is_development(version) {
        // The crates keep the last stable version: only the programs, which read ORBITERS_VERSION, recompile.
        println!("Version {version}. Commit .cargo/config.toml, then: cargo xtask release --nightly (production) or --dev (this computer's development feed)");
    } else {
        let path = root().join("Cargo.toml");
        std::fs::write(&path, with_crate_version(&std::fs::read_to_string(&path)?, version)?)?;
        run(cargo().args(["update", "--workspace", "--offline"]))?;
        println!("Version {version}. Commit .cargo/config.toml, Cargo.toml and Cargo.lock, push, then: cargo xtask release");
    }
    Ok(())
}

/// `dist`, on this platform; on one that has no release of its own, nothing.
/// The release notes in `file` (Markdown, English), with their translations from `<name>.<tag>.md` beside it (`notes.fr.md`,
/// `notes.pt-BR.md`) when there are: one text, each translation after its marker (`orbiters_update::notes_with`). The app
/// shows the person's language; GitHub's release the English.
fn notes_file(file: &Path) -> anyhow::Result<String> {
    let english = std::fs::read_to_string(file).with_context(|| file.display().to_string())?;
    let stem = file.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let mut translations = Vec::new();
    // The app's languages but English (orbiters_i18n's tags). Not the furry English: every app up to 0.3.17 would show it to all who read English
    // (`orbiters_update::notes_in` takes any section of the reader's language).
    for tag in ["es", "fr", "ja", "pt-BR", "ko", "pl", "zh-Hans", "ru", "de"] {
        let beside = file.with_file_name(format!("{stem}.{tag}.md"));
        match std::fs::read_to_string(&beside) {
            Ok(text) => translations.push((tag.to_string(), text)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e).with_context(|| beside.display().to_string()),
        }
    }
    Ok(orbiters_update::notes_with(&english, &translations))
}

fn make(config: &Config, source: &commit::Source, unsigned: bool, channel: &str, notes: String, programs: Option<PathBuf>, profile: Profile) -> anyhow::Result<PathBuf> {
    let channel = channel.to_string();
    if cfg!(target_os = "macos") {
        macos::dist(config, &macos::Options { channel, notes, profile, source })
    } else if cfg!(windows) {
        dist::dist(config, &dist::Options { unsigned, channel, notes, programs, profile, source })
    } else {
        anyhow::bail!("no release is made on this platform (docs/releasing.md)")
    }
}

/// Everything a version bump needs: the commit, named and checked; `dist`, the tag, `publish`, the GitHub release.
/// `unsigned`: before Authenticode signing is set up, a setup without signatures.
fn release(config: &Config, run: &Run<'_>, unsigned: bool) -> anyhow::Result<()> {
    let (channel, notes) = (run.channel, run.notes.clone());
    let version = release_version()?;
    let tag = format!("desktop-v{version}");
    let source = commit::Source::clean(root())?;
    run.expected_head(&source)?;
    println!("Releasing {version} from {}", source.named());
    models::check(false)?;
    if channel == orbiters_update::STABLE {
        source.on_main()?;
    } else {
        source.push()?;
    }
    source.push_contracts()?;
    source.may_tag(&tag)?;
    publish::ensure_newer(&version, channel)?;

    let dist = make(config, &source, unsigned, channel, notes.clone(), None, Profile::Stable)?;
    put_out(config, &source, run, &version, &notes, unsigned, Feed::Production)?;
    println!("\nOrbiters - N4N0 {version} is released on {channel} and GitHub ({}), from {}.", dist.display(), source.commit);
    mirror_to_development(config, &version, channel);
    Ok(())
}

/// Production's releases go to the development environment's feed on this computer too, when it has one: installs
/// switched to the development environment (the owner's) read only that feed, and would otherwise stay on its last
/// build for ever (review CH-01: the stable bridge first of all). Its failure is said, not fatal: production has it.
fn mirror_to_development(config: &Config, version: &str, channel: &str) {
    println!("\n== The development environment's feed");
    match publish::publish_dev(config, version, channel, false).and_then(|p| p.served()) {
        Ok(()) => println!("{version} is on the development feed's {channel}.json too."),
        Err(e) => println!("Not on the development feed ({e:#}): `cargo xtask publish --dev --channel {channel}` once its server runs."),
    }
}

/// `cargo xtask check-dist`: what `dist` made, checked as the app checks an update before running it, and its payload
/// unpacked as the setup unpacks it (every file against the payload's index), into a folder of its own.
fn check_dist(version: &str, channel: &str, keep: Option<PathBuf>) -> anyhow::Result<()> {
    let release = publish::built(version, channel)?;
    println!("{channel}.json: signed with the release key, {version}, made of {}, naming the setup beside it ({} bytes, SHA-256 {}).", release.commit, release.installer.size, release.installer.sha256);
    let setup = target_dir().join("dist").join(version).join(format!("OrbitersSetup-{version}.exe"));
    let bytes = std::fs::read(&setup).with_context(|| setup.display().to_string())?;
    let (at, len) = payload_in(&bytes, version)?;
    println!(
        "The payload: appended after the setup program at byte {at}, {len} bytes, exactly one zstd frame of {version}, SHA-256 {}.",
        orbiters_update::hex(&{
            use sha2::Digest as _;
            sha2::Sha256::digest(&bytes[at..at + len])
        })
    );
    // Without --keep, the programs go to a temp folder of this run's own that is removed afterwards (247 MB at every release
    // otherwise); with it, to a new or empty folder, never over what a folder already holds (review UP-01).
    let kept = keep.is_some();
    let into = unpack_destination(keep)?;
    let started = std::time::Instant::now();
    let unpacked = orbiters_update::payload::unpack(&bytes[at..at + len], &into, |_, _, _| {});
    let seconds = started.elapsed().as_secs_f64();
    if !kept {
        let _ = std::fs::remove_dir_all(&into);
    }
    let index = unpacked?;
    let place = if kept { format!("into {}", into.display()) } else { "into a temp folder, removed since".to_string() };
    println!("The payload unpacks: {} files, {} MB, each as its index says, in {seconds:.1} s, {place}.", index.files.len(), index.total() >> 20);
    Ok(())
}

/// Where `check-dist` unpacks: `keep`, made if it is not there, used if it is an empty folder, and refused if it holds
/// anything (it is never emptied: review UP-01, `--keep` erased a folder of earlier extractions and notes); without it, a
/// new temporary folder made for this run alone (made exclusively: an existing one of that name is never taken).
fn unpack_destination(keep: Option<PathBuf>) -> anyhow::Result<PathBuf> {
    match keep {
        Some(into) => {
            match std::fs::read_dir(&into) {
                Ok(mut entries) => anyhow::ensure!(
                    entries.next().is_none(),
                    "{} already holds files: --keep unpacks only into a new or empty folder, and never empties one",
                    into.display()
                ),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => std::fs::create_dir_all(&into).with_context(|| into.display().to_string())?,
                Err(e) => return Err(e).with_context(|| format!("{} is no folder to unpack into", into.display())),
            }
            Ok(into)
        }
        None => {
            let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or_default();
            let into = std::env::temp_dir().join(format!("orbiters-check-dist-{}-{nanos}", std::process::id()));
            std::fs::create_dir(&into).with_context(|| format!("{} cannot be made", into.display()))?;
            Ok(into)
        }
    }
}

/// Where in a setup its payload is (start, length), found as the setup finds it (`overlay::locate`, after the program and
/// before any signature), and refused unless it is exactly one whole zstd frame (the length the setup reads is the
/// frame's: nothing before it, nothing after) whose archive is of `version`.
fn payload_in(setup: &[u8], version: &str) -> anyhow::Result<(usize, usize)> {
    let (at, len) = overlay::locate(&mut std::io::Cursor::new(setup))?.context("the setup has no payload appended after it (or its mark is broken)")?;
    let (at, len) = (at as usize, len as usize);
    let payload = &setup[at..at + len];
    let frame = zstd::zstd_safe::find_frame_compressed_size(payload).map_err(|e| anyhow::anyhow!("the payload is not one zstd frame: {e}"))?;
    anyhow::ensure!(frame == len, "the setup reads {len} bytes of payload, its zstd frame is {frame}");
    let index = orbiters_update::payload::read_index(payload)?;
    anyhow::ensure!(index.version == version, "the payload is of {}, not {version}", index.version);
    Ok((at, len))
}

/// Whether a `release` already in `dist/` may go out as the release of `commit` with `notes`: made of that very commit (not
/// `<commit>+changes`, which a checkout changed during the build gets) and announcing what this release announces.
fn reusable(release: &orbiters_update::Release, commit: &str, notes: &str) -> anyhow::Result<()> {
    anyhow::ensure!(release.commit == commit, "the setup there was made of {:?}, not of {commit}", release.commit);
    anyhow::ensure!(release.notes == notes, "the setup there was made with other notes");
    Ok(())
}

/// What `--reuse-dist` does with the release `built` in `dist/<version>/` for the release of `commit` with `notes`: that
/// setup goes out (`Some`), or it is built now (`None`: none there, or one of this very commit made while the checkout
/// changed, or with other notes), or nothing at all: a setup there of ANOTHER commit means HEAD is not the commit that was
/// built and tested beside the tests, and building HEAD now would put out code no test ran on (review UP-03).
fn reuse(built: anyhow::Result<orbiters_update::Release>, commit: &str, notes: &str) -> anyhow::Result<Option<orbiters_update::Release>> {
    let release = match built {
        Ok(release) => release,
        Err(why) => {
            println!("No setup to reuse, so it is built now: {why:#}");
            return Ok(None);
        }
    };
    let of = release.commit.strip_suffix("+changes").unwrap_or(&release.commit);
    anyhow::ensure!(
        of == commit,
        "the setup in dist/{} was made of {}, and this checkout is at {commit}: HEAD is not the commit that was built and tested, so nothing is built or released          (release the tested commit, or run the whole gate again for this one)",
        release.version,
        release.commit
    );
    match reusable(&release, commit, notes) {
        Ok(()) => Ok(Some(release)),
        Err(why) => {
            println!("No setup to reuse, so it is built now: {why:#}");
            Ok(None)
        }
    }
}

/// What a release run was asked: its channel, its notes, how to name them again in a command that finishes it, and the
/// commit the tests ran on (`--expect-commit`).
struct Run<'a> {
    channel: &'a str,
    notes: String,
    /// ` --notes <file>`, or nothing.
    resume: String,
    expect: Option<String>,
}

impl Run<'_> {
    /// Refuses a checkout that is not at the commit the tests ran on (review UP-03: another commit landed in the checkout
    /// between the gate's tests and this release, and was released under their result).
    fn expected_head(&self, source: &commit::Source) -> anyhow::Result<()> {
        if let Some(expected) = &self.expect {
            anyhow::ensure!(
                expected.len() >= 7 && source.commit.starts_with(expected.as_str()),
                "this checkout is at {}, not at {expected}, the commit the tests ran on: nothing was done",
                source.commit
            );
        }
        Ok(())
    }
}

fn resume_of(rest: &[String]) -> String {
    value(rest, "--notes").map(|file| format!(" --notes {file}")).unwrap_or_default()
}

/// Which feed a release puts its build on.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Feed {
    Production,
    Development,
}

/// What the setup chosen for `source` in `dist/<version>/` is, checked against it (review UP-04): made of that commit, and
/// its SHA-256, checked again before each upload. `None` only on a Mac without the release key, which makes no release file.
fn expected_of(version: &str, channel: &str, source: &commit::Source) -> anyhow::Result<Option<publish::Expected>> {
    let release_file = target_dir().join("dist").join(version).join(format!("{channel}.json"));
    if cfg!(target_os = "macos") && !release_file.exists() {
        return Ok(None);
    }
    let release = publish::built(version, channel)?;
    anyhow::ensure!(release.commit == source.commit, "dist/{version} holds a setup of {}, not of {}: nothing was released", release.commit, source.commit);
    Ok(Some(publish::Expected { commit: release.commit, sha256: release.installer.sha256 }))
}

/// The tag, the feed, GitHub and the read-back, for the setup chosen. Up to the feed's change a failure leaves nothing out
/// (the tag aside, which a run again takes as it is); after it, a failure says that the build IS out on the feed, and the
/// exact command that finishes the rest (review UP-08: "NOT RELEASED" and a full release again, refused, were said).
fn put_out(config: &Config, source: &commit::Source, run: &Run<'_>, version: &str, notes: &str, unsigned: bool, feed: Feed) -> anyhow::Result<()> {
    let channel = run.channel;
    let expected = expected_of(version, channel, source)?;
    // The tag first: it is the version's, taken once, before anybody hears of the release.
    source.tag(&format!("desktop-v{version}"), &format!("Orbiters - N4N0 {version}"))?;
    let published = match feed {
        Feed::Production => publish::publish_expecting(config, version, channel, false, expected.as_ref())?,
        Feed::Development => publish::publish_dev_expecting(config, version, channel, false, expected.as_ref())?,
    };
    let github = publish::github_expecting(version, notes, unsigned, expected.as_ref());
    after_feed(version, channel, feed, github, published.served(), &run.resume)
}

/// What the end of a release says once the feed changed: the GitHub release and the feed's read-back, each failure as
/// what it is, with the command that finishes it (`RESUME:` on a line of its own, for the release scripts).
fn after_feed(version: &str, channel: &str, feed: Feed, github: anyhow::Result<()>, served: anyhow::Result<()>, resume_notes: &str) -> anyhow::Result<()> {
    let target = format!("CARGO_TARGET_DIR={}", target_dir().display());
    let (name, dev) = match feed {
        Feed::Production => ("production", ""),
        Feed::Development => ("development", " --dev"),
    };
    match (github, served) {
        (Ok(()), Ok(())) => Ok(()),
        (Err(e), served) => {
            let command = format!("{target} cargo xtask github{resume_notes}");
            println!("RESUME: {command}");
            let feed_said = match served {
                Ok(()) => "and served back".to_string(),
                Err(s) => format!("though not served back yet ({s:#})"),
            };
            anyhow::bail!("{version} IS OUT on the {name} feed's {channel} channel, {feed_said}; only its GitHub release failed ({e:#}). Finish it with: {command}")
        }
        (Ok(()), Err(e)) => {
            let command = format!("{target} cargo xtask publish{dev} --channel {channel}");
            println!("RESUME: {command}");
            anyhow::bail!("{version} was written to the {name} feed's {channel} channel and is on GitHub, but the feed did not serve it back ({e:#}). Look at the feed, then: {command}")
        }
    }
}

/// Where a `release --dev` puts its build: the development feed when this computer has one and (on a Mac) the release
/// key to sign for it; otherwise GitHub only. The speech models are checked where that build's installs read them
/// (review UP-12: a Mac with no development server checked a server that is not there, and stopped).
fn dev_destination(feed: Option<&Path>, mac: bool, has_key: bool) -> bool {
    feed.is_some() && (!mac || has_key)
}

/// `cargo xtask preflight`: what a release of that kind checks before anything changes, alone (review UP-08: the release
/// scripts found a stale model copy or a server behind only after their version commit was pushed).
fn preflight(config: &Config, rest: &[String]) -> anyhow::Result<()> {
    if flag(rest, "--nightly") {
        models::check(false)?;
        for channel in [orbiters_update::channels::NIGHTLY, orbiters_update::STABLE] {
            match publish::served_release(channel)? {
                Some(out) => println!("production's {channel}.json: {} (signed with the release key)", out.version),
                None => println!("production has no {channel} release yet"),
            }
        }
        match publish::server_runs_main(config) {
            Ok(said) => println!("{said}"),
            Err(e) if flag(rest, "--server-behind") => println!("Production's server may be behind (--server-behind): {e:#}"),
            Err(e) => return Err(e),
        }
    } else if flag(rest, "--dev") {
        let feed = config.dev_feed()?;
        let to_feed = dev_destination(feed.as_deref(), cfg!(target_os = "macos"), private_key(config).is_ok());
        models::check(to_feed)?;
        if to_feed {
            orbiters_update::set_development(true);
            for channel in [orbiters_update::channels::NIGHTLY, orbiters_update::STABLE] {
                match publish::served_release(channel)? {
                    Some(out) => println!("the development feed's {channel}.json: {} (signed with the release key)", out.version),
                    None => println!("the development feed has no {channel} release yet"),
                }
            }
        } else {
            println!("This computer puts development builds on GitHub only: no development feed to check.");
        }
    } else {
        anyhow::bail!("preflight --nightly or --dev");
    }
    println!("PREFLIGHT OK");
    Ok(())
}

/// The newest stable version released: the highest `desktop-vX.Y.Z` tag here or at origin (asked, when it answers).
fn newest_stable() -> Option<String> {
    let here = Command::new("git").current_dir(root()).args(["tag", "-l", "desktop-v*"]).output().ok().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    let origin = Command::new("git")
        .current_dir(root())
        .args(["ls-remote", "--tags", "origin", "desktop-v*"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    here.lines()
        .chain(origin.lines())
        .filter_map(|l| l.rsplit("desktop-v").next())
        .map(|v| v.trim_end_matches("^{}").trim().to_string())
        .filter(|v| orbiters_update::channels::is_stable_version(v))
        .max_by(|a, b| semver::Version::parse(a).unwrap().cmp(&semver::Version::parse(b).unwrap()))
}

/// The next nightly build's version after `current`, above `stable` (the newest stable released): `0.3.2-nightly.1` after
/// `0.3.1`, `0.3.2-nightly.5` after `0.3.2-nightly.4`; once a stable of that version or a later one exists, the patch
/// after it, `.1` (0.3.14-nightly.1 once 0.3.13 is out: review CH-01, a nightly below the stable reaches no one).
fn next_dev_version(current: &str, stable: Option<&str>) -> anyhow::Result<String> {
    let next = next_after(current)?;
    match stable.and_then(|s| semver::Version::parse(s).ok()) {
        Some(stable) if !orbiters_update::is_newer(&next, &stable.to_string()) => {
            let word = orbiters_update::channels::NIGHTLY_PRE;
            Ok(format!("{}.{}.{}-{word}.1", stable.major, stable.minor, stable.patch + 1))
        }
        _ => Ok(next),
    }
}

fn next_after(current: &str) -> anyhow::Result<String> {
    let mut v = semver::Version::parse(current).with_context(|| format!("{current} is not a version"))?;
    let pre = v.pre.as_str().to_string();
    let n = [orbiters_update::channels::NIGHTLY_PRE, orbiters_update::channels::DEV_PRE]
        .iter()
        .find_map(|word| pre.strip_prefix(word).and_then(|n| n.strip_prefix('.')).and_then(|n| n.parse::<u64>().ok()));
    // The numbers go on across the rename (`-dev.67`, then `-nightly.68`): one sequence of builds.
    let word = orbiters_update::channels::NIGHTLY_PRE;
    match n {
        Some(n) => v.pre = semver::Prerelease::new(&format!("{word}.{}", n + 1))?,
        None => {
            anyhow::ensure!(v.pre.is_empty(), "{current} is a pre-release that is not a nightly build");
            v.patch += 1;
            v.pre = semver::Prerelease::new(&format!("{word}.1"))?;
        }
    }
    Ok(v.to_string())
}

/// A development build (`cargo xtask bump --dev` first, committed): its commit is named and pushed, built with
/// [`Profile::Dev`] and packed as a release, tagged, put in the development environment's feed on this computer, where
/// installed apps switched to the development environment find it within two minutes, and made a GitHub pre-release.
///
/// `reuse_dist`: when `target/dist/<version>/` already holds a setup and a signed release file made of this very commit, with
/// nothing changed in the checkout while it was built (`dist` names such a build `<commit>+changes`), with these notes and for
/// this channel, that setup goes out instead of a new build. The release scripts build it while the tests run, before they
/// know whether it is to go out at all; anything else about it, and it is built again here.
fn release_dev(config: &Config, run: &Run<'_>, reuse_dist: bool) -> anyhow::Result<()> {
    let (channel, notes) = (run.channel, run.notes.clone());
    let version = release_version()?;
    anyhow::ensure!(is_development(&version), "{version} is not a development version: cargo xtask bump --dev, commit, then release --dev");
    let tag = format!("desktop-v{version}");
    let source = commit::Source::clean(root())?;
    run.expected_head(&source)?;
    println!("Releasing {version} from {}", source.named());
    source.may_tag(&tag)?;
    publish::ensure_newer_dev(config, &version, channel)?;
    models::check(dev_destination(config.dev_feed()?.as_deref(), cfg!(target_os = "macos"), private_key(config).is_ok()))?;
    // Before the build, which is long: the version is claimed in seconds, and origin has what the release names.
    source.push_contracts()?;
    source.push()?;
    let notes = if notes.is_empty() { format!("Development build {version} ({})", source.short()) } else { notes };
    let reused = if reuse_dist { reuse(publish::built(&version, channel), &source.commit, &notes)? } else { None };
    let dist = match reused {
        Some(release) => {
            println!("
== Programs {version}
The setup made at {} of {} is the one released: nothing is built again.", release.released, source.short());
            target_dir().join("dist").join(&version)
        }
        None => make(config, &source, true, channel, notes.clone(), None, Profile::Dev)?,
    };
    // Every build Enzo is to try is also on GitHub's releases (a pre-release), tagged on that commit.
    put_out(config, &source, run, &version, &notes, true, Feed::Development)?;
    println!("\nOrbiters - N4N0 {version} is in the development environment ({}) and on GitHub's releases, from {}.", dist.display(), source.commit);
    Ok(())
}

/// A nightly build on production's feed (`cargo xtask bump --nightly` first, committed): as [`release_dev`] (pushes
/// first, builds with [`Profile::Dev`] or puts out the setup built beside the tests, tags, GitHub pre-release), published to
/// `nightly.json` on orbiters.cc, where every install on the nightly channel finds it within 30 minutes. Before anything
/// is pushed: production's server must already run the server's main ([`publish::server_runs_main`]), since a nightly
/// talks to production.
fn release_nightly(config: &Config, run: &Run<'_>, reuse_dist: bool, unsigned: bool, server_behind: bool) -> anyhow::Result<()> {
    let (channel, notes) = (run.channel, run.notes.clone());
    let version = release_version()?;
    publish::fits(&version, channel)?;
    let tag = format!("desktop-v{version}");
    let source = commit::Source::clean(root())?;
    run.expected_head(&source)?;
    println!("Releasing {version} on nightly from {}", source.named());
    source.may_tag(&tag)?;
    models::check(false)?;
    publish::ensure_newer(&version, channel)?;
    // Above production's stable too, or no nightly install takes it (they read stable.json as well): review CH-01.
    if let Some(stable) = publish::served_release(orbiters_update::STABLE)? {
        anyhow::ensure!(orbiters_update::is_newer(&version, &stable.version), "{version} is not after the stable {} out: cargo xtask bump --nightly", stable.version);
    }
    match publish::server_runs_main(config) {
        Ok(said) => println!("{said}"),
        Err(e) if server_behind => println!("Published although production's server may be behind (--server-behind): {e:#}"),
        Err(e) => return Err(e.context("not published (--server-behind publishes anyway, when every new route this build uses has its fallback)")),
    }
    source.push_contracts()?;
    source.push()?;
    let notes = if notes.is_empty() { format!("Nightly build {version} ({})", source.short()) } else { notes };
    let reused = if reuse_dist { reuse(publish::built(&version, channel), &source.commit, &notes)? } else { None };
    let dist = match reused {
        Some(release) => {
            println!("\n== Programs {version}\nThe setup made at {} of {} is the one released: nothing is built again.", release.released, source.short());
            target_dir().join("dist").join(&version)
        }
        None => make(config, &source, unsigned, channel, notes.clone(), None, Profile::Dev)?,
    };
    put_out(config, &source, run, &version, &notes, unsigned, Feed::Production)?;
    // Out and served back: the oldest nightlies' folders go (each 111 MB; GitHub keeps them all).
    publish::prune_production(config, &version);
    println!("\nOrbiters - N4N0 {version} is out on nightly ({}) and on GitHub's releases (a pre-release), from {}.", dist.display(), source.commit);
    mirror_to_development(config, &version, channel);
    Ok(())
}

/// `cargo xtask promote <nightly version>`: whether that nightly may become the next stable release, and how. A stable
/// release is not the nightly's setup put on another channel: it carries its own version (`X.Y.Z`, which the programs
/// are built with) and the full profile (thin LTO, one codegen unit), so it is built again, from the nightly's very
/// commit with only the version changed.
fn promote(nightly: &str) -> anyhow::Result<()> {
    anyhow::ensure!(orbiters_update::channels::is_nightly_version(nightly), "{nightly} is not a nightly version");
    let key = orbiters_update::public_key().context("no release key in this build")?;
    let (policy, _) = orbiters_update::channels::continue_policy(None, orbiters_update::net::fetch_policy(&key)).map_err(|why| anyhow::anyhow!("the channel policy: {why}"))?;
    anyhow::ensure!(!policy.is_withdrawn(nightly), "{nightly} was withdrawn");
    let out = orbiters_update::net::fetch_release(orbiters_update::channels::NIGHTLY, &key)?;
    anyhow::ensure!(!orbiters_update::is_newer(nightly, &out.version), "{nightly} is not out on nightly (it has {})", out.version);
    let stable = semver::Version::parse(nightly)?;
    let stable = format!("{}.{}.{}", stable.major, stable.minor, stable.patch);
    let tag = format!("desktop-v{nightly}");
    println!(
        "{nightly} is out on nightly and not withdrawn. To release it as {stable}, built again from the same commit with only the version changed:\n\n  \
         git worktree add --detach ../promote-{stable} {tag} && cd ../promote-{stable} && git submodule update --init contracts\n  \
         cargo xtask bump {stable} && git add .cargo/config.toml Cargo.toml Cargo.lock && git commit -m \"Orbiters - N4N0 {stable}\" && git push origin HEAD:refs/heads/release/{stable}\n  \
         cargo xtask release --notes <file>\n\n\
         `release` takes a stable commit that is main's, or one whose parent is a nightly's tagged commit on main and that changes \
         only the version (Source::on_main)."
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Batch 1216 [6]: `--notes notes.md` takes `notes.fr.md` and the other translations beside it into the one text.
    #[test]
    fn release_notes_take_their_translations_from_beside_them() {
        let at = std::env::temp_dir().join(format!("xtask-notes-{}", std::process::id()));
        std::fs::create_dir_all(&at).unwrap();
        std::fs::write(at.join("notes.md"), "- **New.** English\n").unwrap();
        std::fs::write(at.join("notes.fr.md"), "- **Nouveau.** Français\n").unwrap();
        std::fs::write(at.join("notes.pt-BR.md"), "- Português\n").unwrap();
        std::fs::write(at.join("other.es.md"), "- not these notes\n").unwrap();
        let notes = notes_file(&at.join("notes.md")).unwrap();
        let _ = std::fs::remove_dir_all(&at);
        assert_eq!(orbiters_update::notes_in(&notes, "en"), "- **New.** English");
        assert_eq!(orbiters_update::notes_in(&notes, "fr"), "- **Nouveau.** Français");
        assert_eq!(orbiters_update::notes_in(&notes, "pt-BR"), "- Português");
        assert_eq!(orbiters_update::notes_in(&notes, "es"), "- **New.** English", "no Spanish beside it");
    }

    /// Review CH-07: a missing value, an unknown or a repeated option stops `channels` before anything is read or written
    /// (`--to` without its folder must never mean production).
    #[test]
    fn options_are_checked_before_anything_is_done() {
        let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let valued = ["--default", "--withdraw", "--to"];
        assert!(strict(&args(&["--withdraw", "0.3.13-nightly.70", "--to", "F"]), &[], &valued).is_ok());
        assert!(strict(&args(&["--withdraw", "0.3.13-nightly.70", "--to"]), &[], &valued).is_err(), "--to without its folder");
        assert!(strict(&args(&["--to", "--withdraw", "0.3.13-nightly.70"]), &[], &valued).is_err(), "an option taken for the folder");
        assert!(strict(&args(&["--withdraw", "0.3.13-nightly.70", "--tO", "F"]), &[], &valued).is_err(), "a misspelt one");
        assert!(strict(&args(&["--default", "stable", "--default", "nightly"]), &[], &valued).is_err(), "twice");
    }

    /// Every command line the go-live checklist and the rehearsal run passes the very option lists the commands check
    /// with (the first rehearsal stopped on `simulate --expect`, an option its list had left out).
    #[test]
    fn the_checklist_command_lines_are_accepted() {
        let args = |line: &str| line.split_whitespace().map(str::to_string).collect::<Vec<_>>();
        for line in [
            "--running 0.3.12 --format 0 --channel stable --expect stay",
            "--dev --running 0.3.13-dev.68 --format 0 --channel stable --expect update:0.3.13",
            "--to F --running 0.3.14-nightly.2 --channel stable --staged 0.3.13 --purpose stable --expect stay --expect-staged installed",
        ] {
            assert!(strict(&args(line), simulate::FLAGS, simulate::VALUED).is_ok(), "simulate {line}");
        }
        for line in ["--default nightly", "--to F --default nightly", "--withdraw A --back-to B --channel nightly", "--restore A"] {
            assert!(strict(&args(line), &[], CHANNELS_VALUED).is_ok(), "channels {line}");
        }
        for line in ["--channel nightly --to F", "--dev --channel stable", "--dev --nightly", "--force --channel stable"] {
            assert!(strict(&args(line), PUBLISH_FLAGS, PUBLISH_VALUED).is_ok(), "publish {line}");
        }
        assert!(strict(&args("--running 0.3.12 --expcet stay"), simulate::FLAGS, simulate::VALUED).is_err());
    }

    /// Review UP-03: `--reuse-dist` with a setup there of another commit (HEAD moved after the tests) refuses, never builds
    /// HEAD; one of this commit made while the checkout changed, or with other notes, or none, is built again (same commit).
    #[test]
    fn a_setup_of_another_commit_is_a_refusal_never_a_new_build() {
        let release = |commit: &str, notes: &str| orbiters_update::Release {
            data_format: 0,
            product: orbiters_update::PRODUCT.into(),
            channel: "nightly".into(),
            version: "0.3.14-nightly.65".into(),
            released: String::new(),
            commit: commit.into(),
            notes: notes.into(),
            installer: orbiters_update::Artifact { url: String::new(), sha256: "00".into(), size: 1 },
        };
        let (tested, landed) = ("d22079be6a3892a204ff4faba98fda5a58001721", "0ac5616c0e2d18103c5890a9b595ce234bfbe6be");
        assert!(reuse(Ok(release(tested, "N")), tested, "N").unwrap().is_some(), "the tested commit's setup goes out");
        let refused = reuse(Ok(release(tested, "N")), landed, "N").expect_err("HEAD moved after the tests");
        assert!(format!("{refused:#}").contains("nothing is built or released"), "{refused:#}");
        assert!(reuse(Ok(release(&format!("{tested}+changes"), "N")), landed, "N").is_err(), "another commit, changed too");
        assert!(reuse(Ok(release(&format!("{tested}+changes"), "N")), tested, "N").unwrap().is_none(), "the same commit: built again");
        assert!(reuse(Ok(release(tested, "Other")), tested, "N").unwrap().is_none(), "other notes: built again");
        assert!(reuse(Err(anyhow::anyhow!("no dist")), tested, "N").unwrap().is_none());
        // --expect-commit: HEAD must be the commit the tests ran on.
        let run = |expect: Option<&str>| Run { channel: "nightly", notes: String::new(), resume: String::new(), expect: expect.map(String::from) };
        let source = commit::Source::any(root()).unwrap();
        run(None).expected_head(&source).unwrap();
        run(Some(&source.commit)).expected_head(&source).unwrap();
        run(Some(&source.commit[..12])).expected_head(&source).unwrap();
        assert!(run(Some(landed)).expected_head(&source).is_err() || source.commit == landed);
        assert!(run(Some("d22")).expected_head(&source).is_err(), "too short to name a commit");
        let args = |list: &[&str]| list.iter().map(|a| a.to_string()).collect::<Vec<_>>();
        assert!(format!("{:#}", run_command(&args(&["release", "--nightly", "--expect-commit"])).unwrap_err()).contains("--expect-commit needs"));
    }

    /// Review UP-08: once the feed changed, a failure says the build IS out and names the exact command that finishes it
    /// (never a full release again, which refuses the version that is out).
    #[test]
    fn a_failure_after_the_feed_changed_says_what_is_out_and_how_to_finish() {
        let fail = || Err(anyhow::anyhow!("simulated"));
        after_feed("0.3.14-nightly.65", "nightly", Feed::Production, Ok(()), Ok(()), "").unwrap();
        let github = format!("{:#}", after_feed("0.3.14-nightly.65", "nightly", Feed::Production, fail(), Ok(()), " --notes n.md").unwrap_err());
        assert!(github.contains("IS OUT on the production feed's nightly channel") && github.contains("cargo xtask github --notes n.md"), "{github}");
        assert!(!github.contains("NOT RELEASED") && !github.contains("xtask release"), "{github}");
        let both = format!("{:#}", after_feed("0.3.14-nightly.65", "nightly", Feed::Development, fail(), fail(), "").unwrap_err());
        assert!(both.contains("IS OUT on the development feed") && both.contains("not served back yet"), "{both}");
        let served = format!("{:#}", after_feed("0.3.14-nightly.65", "nightly", Feed::Development, Ok(()), fail(), "").unwrap_err());
        assert!(served.contains("is on GitHub") && served.contains("cargo xtask publish --dev --channel nightly"), "{served}");
    }

    /// Review UP-01: `check-dist --keep` never empties a folder that holds anything, makes one that is not there and takes an
    /// empty one; without it, a folder of the run's own.
    #[test]
    fn keeping_a_checked_setup_never_erases_a_folder() {
        let at = std::env::temp_dir().join(format!("xtask-keep-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&at);
        let full = at.join("full");
        std::fs::create_dir_all(full.join("earlier")).unwrap();
        std::fs::write(full.join("review notes.md"), b"mine").unwrap();
        let refused = unpack_destination(Some(full.clone())).expect_err("a folder holding files");
        assert!(format!("{refused:#}").contains("already holds files"), "{refused:#}");
        assert_eq!(std::fs::read(full.join("review notes.md")).unwrap(), b"mine", "nothing was removed");
        assert!(full.join("earlier").is_dir());
        let new = at.join("new").join("deeper");
        assert_eq!(unpack_destination(Some(new.clone())).unwrap(), new);
        assert!(new.is_dir());
        assert_eq!(unpack_destination(Some(new.clone())).unwrap(), new, "an empty folder is taken");
        let (a, b) = (unpack_destination(None).unwrap(), unpack_destination(None).unwrap());
        assert_ne!(a, b, "each run's own temporary folder");
        let _ = (std::fs::remove_dir(&a), std::fs::remove_dir(&b), std::fs::remove_dir_all(&at));
    }

    /// Review UP-12: a `release --dev` that puts its build on GitHub only (a Mac without a development server, or without
    /// the release key) checks the speech models where its installs read them, production's copy; one for the development
    /// feed checks that feed's. No network: the choice alone.
    #[test]
    fn the_models_are_checked_where_that_release_s_installs_read_them() {
        let feed = std::path::PathBuf::from("feed");
        assert!(dev_destination(Some(&feed), false, false), "Windows with a development feed");
        assert!(dev_destination(Some(&feed), true, true), "a Mac with the server and the key");
        assert!(!dev_destination(None, true, true), "a Mac without a server: GitHub only");
        assert!(!dev_destination(Some(&feed), true, false), "a Mac without the release key: GitHub only");
        assert!(orbiters_update::feed_of(false).starts_with("https://"), "GitHub-only builds are checked on production's copy");
        assert_eq!(orbiters_update::feed_of(true), orbiters_update::DEVELOPMENT_FEED);
        // The command is refused without its kind.
        let args = |list: &[&str]| list.iter().map(|a| a.to_string()).collect::<Vec<_>>();
        assert!(run_command(&args(&["preflight", "--stable"])).is_err());
    }

    /// The cargo started for a release does not hand this program's package variables to build scripts (ring reran at
    /// every version bump), and keeps cargo's own settings.
    #[test]
    fn a_cargo_started_here_gets_none_of_cargo_runs_package_variables() {
        // `cargo test` sets these for this test binary too, as `cargo run` does for xtask.
        assert!(std::env::var_os("CARGO_PKG_VERSION").is_some() && std::env::var_os("CARGO_MANIFEST_DIR").is_some());
        let cmd = cargo();
        let removed: Vec<String> = cmd.get_envs().filter(|(_, v)| v.is_none()).map(|(k, _)| k.to_string_lossy().into_owned()).collect();
        for name in ["CARGO_PKG_VERSION", "CARGO_PKG_VERSION_PRE", "CARGO_PKG_NAME", "CARGO_MANIFEST_DIR"] {
            assert!(removed.iter().any(|r| r == name), "{name} is passed on: {removed:?}");
        }
        for kept in ["CARGO", "CARGO_HOME", "CARGO_TARGET_DIR", "CARGO_INCREMENTAL", "CARGO_BUILD_JOBS"] {
            assert!(!inherited_from_cargo_run(kept), "{kept}");
        }
    }

    /// The feed is the configured folder, or the server's beside the main checkout; one that is not there is said, never made
    /// beside a worktree (2026-11-24), and a Mac without a server has none.
    #[test]
    fn the_development_feed_is_the_one_that_is_served() {
        let at = std::env::temp_dir().join(format!("xtask-feed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&at);
        let (main, worktree) = (at.join("main"), at.join("elsewhere").join("worktree"));
        std::fs::create_dir_all(&main).unwrap();
        std::fs::create_dir_all(worktree.parent().unwrap()).unwrap();
        let git = |args: &[&str]| output(Command::new("git").current_dir(&main).args(["-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "commit.gpgsign=false"]).args(args)).unwrap();
        git(&["init", "-q"]);
        git(&["commit", "-q", "--allow-empty", "-m", "one"]);
        git(&["worktree", "add", "-q", "--detach", worktree.to_str().unwrap()]);
        for root in [&main, &worktree] {
            assert!(format!("{:#}", dev_feed(None, root, false).expect_err("no server")).contains("ORBITERS_DEV_DOWNLOADS"));
            assert_eq!(dev_feed(None, root, true).unwrap(), None, "a Mac without a server");
        }
        std::fs::create_dir_all(at.join("server")).unwrap();
        let feed = at.join("server/docker-data/downloads/desktop");
        std::fs::create_dir_all(&feed).unwrap();
        for root in [&main, &worktree] {
            assert_eq!(dev_feed(None, root, false).unwrap().unwrap().canonicalize().unwrap(), feed.canonicalize().unwrap(), "{}", root.display());
        }
        let configured = at.join("configured");
        assert!(dev_feed(Some(&configured), &main, true).is_err(), "a configured folder that is not there");
        std::fs::create_dir_all(&configured).unwrap();
        assert_eq!(dev_feed(Some(&configured), &main, false).unwrap(), Some(configured));
        let _ = std::fs::remove_dir_all(&at);
    }

    #[test]
    fn the_release_version_is_found_under_env() {
        let toml = "[alias]\nORBITERS_VERSION = \"9\"\n[env]\nCMAKE_POLICY_VERSION_MINIMUM = \"3.5\"\nORBITERS_VERSION = \"0.3.6-dev.2\"\n";
        assert_eq!(env_version_line(toml), Some((4, "0.3.6-dev.2".into())));
        assert_eq!(env_version_line("[env]\nOTHER = \"1\"\n"), None);
        // The repository's own config has one, and a stable one agrees with the crates.
        let version = release_version().unwrap();
        assert!(is_development(&version) || crate_version().unwrap() == version, "{version}");
    }

    /// The repository's ORBITERS_VERSION is never older than its crates' version: a merge that carries an older config
    /// value is caught here, before a bump goes backwards (0.3.6-dev.1 after 0.3.6-dev.7 on 2026-11-16).
    #[test]
    fn the_config_version_is_not_older_than_the_crates() {
        let config = std::fs::read_to_string(root().join(".cargo").join("config.toml")).unwrap();
        let env = env_version_line(&config).unwrap().1;
        let crates = crate_version().unwrap();
        assert!(!orbiters_update::is_newer(&crates, &env), "ORBITERS_VERSION {env} is older than the crates' {crates}");
    }

    /// Bumps go on from the real current version: dev.N gives dev.N+1, also when the config value is stale, and a stable
    /// bump still sets both and is followed by the next patch's dev.1.
    #[test]
    fn a_bump_goes_on_from_the_current_version() {
        let config = |v: &str| format!("[alias]\nxtask = \"run --package xtask --\"\n[env]\nCMAKE_POLICY_VERSION_MINIMUM = \"3.5\"\nORBITERS_VERSION = \"{v}\"\n");
        let crates = |v: &str| format!("[workspace]\nmembers = []\n[workspace.package]\nversion = \"{v}\"\nedition = \"2021\"\n");
        // Both in step on the new scheme.
        let now = current_version(&config("0.3.6-dev.8"), &crates("0.3.6-dev.7")).unwrap();
        assert_eq!(next_dev_version(&now, None).unwrap(), "0.3.6-nightly.9");
        // The stale config of 2026-11-16: the crates' dev.7 wins, the next is dev.8.
        let now = current_version(&config("0.3.5"), &crates("0.3.6-dev.7")).unwrap();
        assert_eq!(now, "0.3.6-dev.7");
        let next = next_dev_version(&now, None).unwrap();
        assert_eq!(next, "0.3.6-nightly.8");
        // A dev bump writes the config alone, and the next bump continues from it.
        let after = with_release_version(&config("0.3.5"), &next).unwrap();
        assert!(after.contains("CMAKE_POLICY_VERSION_MINIMUM = \"3.5\"") && after.contains("xtask = "));
        assert_eq!(next_dev_version(&current_version(&after, &crates("0.3.6-dev.7")).unwrap(), None).unwrap(), "0.3.6-nightly.9");
        // A stable bump sets both; they agree, and the next development version is the next patch's first.
        let (config_after, crates_after) = (with_release_version(&after, "0.3.6").unwrap(), with_crate_version(&crates("0.3.6-dev.7"), "0.3.6").unwrap());
        assert_eq!(current_version(&config_after, &crates_after).unwrap(), "0.3.6");
        assert_eq!(version_line(&crates_after).unwrap().1, "0.3.6");
        assert_eq!(next_dev_version("0.3.6", None).unwrap(), "0.3.7-nightly.1");
        assert!(orbiters_update::is_newer("0.3.6", "0.3.6-dev.8"));
    }

    /// Each program gives the libraries its version first thing (a worker that did not would report the crates'
    /// version, and the shell refuses a worker of another version); setup and the SteamVR driver read it directly.
    #[test]
    fn every_program_gives_the_release_version_at_start() {
        for crate_name in ["orbiters-desktop", "orbiters-capture", "orbiters-reconstruct", "orbiters-voice", "orbiters-call"] {
            let main = std::fs::read_to_string(root().join("crates").join(crate_name).join("src").join("main.rs")).unwrap();
            let body = main.split("fn main()").nth(1).unwrap_or_else(|| panic!("{crate_name} has no main"));
            let first: String = body.lines().skip(1).filter(|l| !l.trim_start().starts_with("//")).take(1).collect();
            assert_eq!(first.trim(), "orbiters_version::set(env!(\"ORBITERS_VERSION\"));", "{crate_name}");
        }
        for (crate_name, file) in [("orbiters-setup", "ui.rs"), ("orbiters-smooth-driver", "lib.rs")] {
            let text = std::fs::read_to_string(root().join("crates").join(crate_name).join("src").join(file)).unwrap();
            assert!(text.contains("env!(\"ORBITERS_VERSION\")") && !text.contains("CARGO_PKG_VERSION"), "{crate_name}");
        }
    }

    #[test]
    fn the_workspace_version_is_found_under_its_section() {
        let toml = "[workspace]\nmembers = []\n\n[workspace.package]\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[package]\nversion = \"9.9.9\"\n";
        assert_eq!(version_line(toml), Some((4, "0.1.0".into())));
        assert_eq!(version_line("[package]\nversion = \"1.0.0\"\n"), None);
    }

    #[test]
    fn development_builds_count_up_after_a_release() {
        assert_eq!(next_dev_version("0.3.1", None).unwrap(), "0.3.2-nightly.1");
        assert_eq!(next_dev_version("0.3.2-nightly.1", None).unwrap(), "0.3.2-nightly.2");
        assert_eq!(next_dev_version("0.3.2-nightly.9", None).unwrap(), "0.3.2-nightly.10");
        // The numbers go on across the rename, and order after the development builds of before.
        assert_eq!(next_dev_version("0.3.13-dev.67", None).unwrap(), "0.3.13-nightly.68");
        assert!(orbiters_update::is_newer("0.3.13-nightly.68", "0.3.13-dev.67"));
        assert!(next_dev_version("0.4.0-beta.1", None).is_err(), "another pre-release is not a development build");
        // Review CH-01: once a stable is out, the next nightly is above it (a nightly below a stable reaches no one).
        assert_eq!(next_dev_version("0.3.13-nightly.69", Some("0.3.12")).unwrap(), "0.3.13-nightly.70", "stable behind: numbering goes on");
        assert_eq!(next_dev_version("0.3.13-nightly.69", Some("0.3.13")).unwrap(), "0.3.14-nightly.1", "after the stable bridge");
        assert_eq!(next_dev_version("0.3.13", Some("0.3.13")).unwrap(), "0.3.14-nightly.1", "main on the stable version");
        assert_eq!(next_dev_version("0.3.14-nightly.1", Some("0.3.13")).unwrap(), "0.3.14-nightly.2");
        assert_eq!(next_dev_version("0.3.13-nightly.69", Some("0.4.0")).unwrap(), "0.4.1-nightly.1");
        assert!(orbiters_update::is_newer("0.3.2-dev.2", "0.3.2-dev.1") && orbiters_update::is_newer("0.3.2", "0.3.2-dev.9"));
    }

    /// A development build replaces the release profile's two slow settings and nothing else, and that profile still
    /// has them: a stable release is compiled as it always was.
    #[test]
    fn development_builds_replace_only_the_slow_settings() {
        assert!(Profile::Stable.cargo_args().is_empty(), "a stable release is the manifest's profile, untouched");
        let dev = Profile::Dev.cargo_args();
        assert!(dev.chunks(2).all(|pair| pair[0] == "--config"));
        let settings: Vec<&str> = dev.chunks(2).map(|pair| pair[1]).collect();
        assert_eq!(settings, ["profile.release.lto=false", "profile.release.codegen-units=256", r#"profile.release.package."*".codegen-units=16"#]);
        let toml = std::fs::read_to_string(root().join("Cargo.toml")).unwrap();
        let release: Vec<&str> = toml.lines().skip_while(|l| l.trim() != "[profile.release]").skip(1).take_while(|l| !l.trim().starts_with('[')).map(str::trim).collect();
        for kept in [r#"lto = "thin""#, "codegen-units = 1", "strip = true"] {
            assert!(release.contains(&kept), "the release profile lost {kept}: {release:?}");
        }
        let args = |list: &[&str]| list.iter().map(|a| a.to_string()).collect::<Vec<_>>();
        assert_eq!(Profile::of(&args(&["--unsigned", "--dev"])), Profile::Dev);
        assert_eq!(Profile::of(&args(&["--unsigned"])), Profile::Stable);
    }

    /// `dist --dev` on a stable version is refused, as a command, before anything is read or built: with `publish` after
    /// it, it shipped development-built programs as a stable release. A development version takes either profile, and
    /// `release --dev`, which only runs on one, keeps building as development builds are.
    #[test]
    fn a_stable_version_is_never_built_as_a_development_build() {
        let args = |list: &[&str]| list.iter().map(|a| a.to_string()).collect::<Vec<_>>();
        // Stable versions, another pre-release, and stable versions whose build metadata or pre-release only looks like
        // a development build's.
        for stable in ["0.3.5", "1.0.0", "0.4.0-beta.1", "1.0.0+build-dev.1", "1.0.0+x-dev.2", "0.3.5-dev.x", "0.3.5-rc-dev.1", "0.3.5-dev"] {
            let version = || Ok(stable.to_string());
            for command_line in [&["dist", "--dev"][..], &["dist", "--dev", "--unsigned"], &["dist", "--unsigned", "--channel", "stable", "--dev"], &["dist", "--programs", "elsewhere", "--dev"]] {
                let refused = command(&args(command_line), &version).expect_err("built a stable version as a development build");
                let said = format!("{refused:#}");
                assert!(said.contains(stable) && said.contains("not a development version"), "{said}");
            }
            assert!(Profile::Dev.for_version(stable).is_err());
            assert_eq!(Profile::Stable.for_version(stable).unwrap(), Profile::Stable);
        }
        // The version is asked for the refusal alone: a failure to read it is the command's failure, not a build.
        assert!(command(&args(&["dist", "--dev"]), &|| anyhow::bail!("no Cargo.toml")).is_err());
        for development in ["0.3.6-dev.1", "0.3.5-dev.32", "0.3.5-dev.33", "0.3.5-dev.33+built.today"] {
            assert!(is_development(development), "{development}");
            assert_eq!(Profile::Dev.for_version(development).unwrap(), Profile::Dev);
            assert_eq!(Profile::Stable.for_version(development).unwrap(), Profile::Stable);
        }
        // What `bump --dev` writes is what the guards take.
        assert!(is_development(&next_dev_version("0.3.5", None).unwrap()) && is_development(&next_dev_version("0.3.5-dev.33", None).unwrap()));
        assert!(!is_development("not a version") && !is_development("1.0.0+build-dev.1"));
    }

    /// `orbiters-test-disk` makes a program skip what keeps a person's files through a power cut. A dev-dependency is never in what is
    /// built for people; anything else would be.
    #[test]
    fn the_app_always_forces_its_files_onto_the_disk() {
        const CRATE: &str = "orbiters-test-disk";
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let mut manifests: Vec<PathBuf> = std::fs::read_dir(root.join("crates")).unwrap().map(|e| e.unwrap().path().join("Cargo.toml")).filter(|p| p.exists()).collect();
        manifests.push(root.join("xtask/Cargo.toml"));
        let mut users = 0;
        for manifest in manifests {
            let mut section = String::new();
            for line in std::fs::read_to_string(&manifest).unwrap().lines().map(str::trim) {
                if line.starts_with('[') {
                    section = line.to_string();
                }
                if line.starts_with('#') || !line.contains(CRATE) || line == format!("name = \"{CRATE}\"") {
                    continue;
                }
                assert!(section.ends_with("dev-dependencies]"), "{}: {CRATE} under {section}", manifest.display());
                users += 1;
            }
        }
        assert!(users > 0, "nobody uses it: this test looks in the wrong place");
    }

    #[test]
    fn options_are_read_after_their_flag() {
        let args: Vec<String> = ["--channel", "beta", "--force"].map(String::from).to_vec();
        assert_eq!(value(&args, "--channel").as_deref(), Some("beta"));
        assert!(flag(&args, "--force"));
        assert_eq!(value(&args, "--notes"), None);
    }
}
