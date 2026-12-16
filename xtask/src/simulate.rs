//! `cargo xtask simulate`: what an install would do with a feed, decided by the very functions the app decides with
//! (`orbiters_update::channels::{continue_policy, choose, authorize}`), every file checked with the release key as the
//! app checks it. Read-only: the rollout's checklist runs it after each step, and the dry run asserts with it.
//!
//! ```text
//! cargo xtask simulate --running 0.3.12                  an install of 0.3.12 that chose no channel, on production
//!   [--channel stable|nightly]                           ... that chose this channel (Settings or the setup)
//!   [--format <n>]                                       ... whose data is of format n (DATA_FORMAT by default; 0 before)
//!   [--to <folder> | --dev]                              a feed folder here, or the development environment's feed
//!   [--staged <version> [--purpose update|rollback|stable]]
//!                                                        with that build downloaded: would its hand-over install it?
//!   [--expect <stay|update:V|rollback:V|refused>] [--expect-staged <installed|dropped>]
//!                                                        fails unless that is the outcome
//! ```

use anyhow::Context as _;
use orbiters_update::channels::{self, Choice, Fetched, Install, Purpose};
use orbiters_update::{Release, SignedRelease};
use std::path::PathBuf;

/// The options `simulate` takes: checked before anything is read.
pub const FLAGS: &[&str] = &["--dev"];
pub const VALUED: &[&str] = &["--to", "--running", "--channel", "--format", "--staged", "--purpose", "--expect", "--expect-staged"];

fn value(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

/// A feed's file, as an app gets it: `None` when the feed has none.
fn read(folder: Option<&PathBuf>, relative: &str) -> anyhow::Result<Option<Vec<u8>>> {
    match folder {
        Some(dir) => match std::fs::read(dir.join(relative)) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e).with_context(|| dir.join(relative).display().to_string()),
        },
        None => orbiters_update::net::fetch_file(relative),
    }
}

/// An install with no remembered policy can fall back only when the file is absent. Propagate read and
/// verification errors intact: a local feed has no network failure stage to report.
fn initial_policy(file: anyhow::Result<Option<Vec<u8>>>, key: &[u8; 32]) -> anyhow::Result<channels::Policy> {
    let fetched = match file? {
        Some(bytes) => Fetched::Signed { policy: channels::SignedPolicy::open(&bytes, key)?, bytes },
        None => Fetched::Missing,
    };
    let (policy, _) = channels::continue_policy(None, fetched).map_err(anyhow::Error::msg)?;
    Ok(policy)
}

/// The first build with channels. Every version below it (0.2.0 .. 0.3.13-dev.68) reads `stable.json` alone, takes a release
/// signed for the stable channel when it is newer, and knows of no policy: simulated by that rule, not by `choose`.
pub const FIRST_WITH_CHANNELS: &str = "0.3.13-nightly.69";

pub fn before_channels(running: &str) -> bool {
    matches!((semver::Version::parse(running), semver::Version::parse(FIRST_WITH_CHANNELS)), (Ok(r), Ok(first)) if r < first)
}

/// What simulating said: the choice and, with `--staged`, the hand-over's answer.
#[derive(Debug, PartialEq)]
pub struct Outcome {
    pub choice: String,
    pub staged: Option<Result<(), String>>,
}

pub fn run(args: &[String]) -> anyhow::Result<()> {
    let running = value(args, "--running").context("--running <version>: the version the install runs")?;
    anyhow::ensure!(semver::Version::parse(&running).is_ok(), "{running} is not a version");
    let chosen = value(args, "--channel");
    if let Some(channel) = &chosen {
        anyhow::ensure!(channels::is_channel(channel), "{channel} is no channel: nightly or stable");
    }
    let format = match value(args, "--format") {
        Some(n) => n.parse().with_context(|| format!("--format {n}"))?,
        None => channels::DATA_FORMAT,
    };
    let folder = value(args, "--to").map(PathBuf::from);
    anyhow::ensure!(!(folder.is_some() && args.iter().any(|a| a == "--dev")), "--to or --dev, not both");
    orbiters_update::set_development(args.iter().any(|a| a == "--dev"));
    let key = orbiters_update::public_key().context("this build of xtask has no release key")?;
    let feed = folder.as_ref().map(|d| d.display().to_string()).unwrap_or_else(orbiters_update::feed);

    if before_channels(&running) {
        anyhow::ensure!(value(args, "--staged").is_none(), "--staged: {running} is from before channels, whose hand-over checks the version only");
        let relative = format!("{}{}.json", orbiters_update::PLATFORM_FOLDER, orbiters_update::STABLE);
        println!("Feed {feed}: an install of {running}, a build from before channels: it reads stable.json alone (no policy, no chosen channel)");
        let choice = match read(folder.as_ref(), &relative)? {
            None => {
                println!("  stable.json: none");
                "stay".to_string()
            }
            Some(bytes) => {
                let release = SignedRelease::open(&bytes, &key, orbiters_update::STABLE).with_context(|| format!("{feed}/{relative}"))?;
                println!("  stable.json: {} (signed for {})", release.version, release.channel);
                if orbiters_update::is_newer(&release.version, &running) { format!("update:{}", release.version) } else { "stay".to_string() }
            }
        };
        println!("DECISION {choice}");
        if let Some(expected) = value(args, "--expect") {
            anyhow::ensure!(choice == expected, "expected {expected}, the install would {choice}");
        }
        return Ok(());
    }
    let policy = initial_policy(read(folder.as_ref(), channels::POLICY_FILE), &key).map_err(|why| anyhow::anyhow!("no policy to go by: {why:#}"))?;
    let channel = chosen.clone().unwrap_or_else(|| policy.default_channel.clone());
    println!("Feed {feed}: policy serial {}, default {}, withdrawn {:?}, back to {:?}", policy.serial, policy.default_channel, policy.withdrawn, policy.back_to);
    println!("An install of {running} (data format {format}) on {channel} ({})", if chosen.is_some() { "chosen" } else { "the default" });

    let mut offered: Vec<Release> = Vec::new();
    for file in channels::feeds_of(&channel) {
        let relative = format!("{}{file}.json", orbiters_update::PLATFORM_FOLDER);
        if let Some(bytes) = read(folder.as_ref(), &relative)? {
            let release = SignedRelease::open(&bytes, &key, file).with_context(|| format!("{feed}/{relative}"))?;
            println!("  {file}.json: {} (data format {})", release.version, release.data_format);
            offered.push(release);
        } else {
            println!("  {file}.json: none");
        }
    }
    let choice = match channels::choose(&channel, &running, format, &offered, &policy) {
        Choice::Stay => "stay".to_string(),
        Choice::Update(r) => format!("update:{}", r.version),
        Choice::Rollback(r) => format!("rollback:{}", r.version),
        Choice::RollbackRefused(r, why) => {
            println!("  ({} refused: {why})", r.version);
            "refused".to_string()
        }
    };
    println!("DECISION {choice}");

    let staged = match value(args, "--staged") {
        None => None,
        Some(version) => {
            let purpose = match value(args, "--purpose").as_deref() {
                None | Some("update") => Purpose::Update,
                Some("rollback") => Purpose::Rollback,
                Some("stable") => Purpose::Stable,
                Some(other) => anyhow::bail!("--purpose {other}: update, rollback or stable"),
            };
            // The staged build's signed release: a channel's head, else the copy archived beside its setup.
            let mut release = offered.iter().find(|r| r.version == version).cloned();
            for file in [channels::NIGHTLY, orbiters_update::STABLE] {
                if release.is_none() {
                    let relative = format!("{}{version}/{file}.json", orbiters_update::PLATFORM_FOLDER);
                    if let Some(bytes) = read(folder.as_ref(), &relative)? {
                        release = Some(SignedRelease::open(&bytes, &key, file).with_context(|| format!("{feed}/{relative}"))?);
                    }
                }
            }
            let release = release.with_context(|| format!("no signed release of {version} in {feed}"))?;
            let at = Install { current: &running, format, channel: &channel, chosen: chosen.is_some(), policy: &policy };
            let answer = channels::authorize(&release, purpose, &at);
            match &answer {
                Ok(()) => println!("STAGED {version} ({purpose:?}): installed at the hand-over"),
                Err(why) => println!("STAGED {version} ({purpose:?}): dropped ({why})"),
            }
            Some(answer)
        }
    };
    let outcome = Outcome { choice, staged };
    if let Some(expected) = value(args, "--expect") {
        anyhow::ensure!(outcome.choice == expected, "expected {expected}, the install would {}", outcome.choice);
    }
    if let Some(expected) = value(args, "--expect-staged") {
        let got = match &outcome.staged {
            Some(Ok(())) => "installed",
            Some(Err(_)) => "dropped",
            None => anyhow::bail!("--expect-staged needs --staged"),
        };
        anyhow::ensure!(got == expected, "expected the staged build {expected}, it would be {got}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_missing_policy_allows_the_builtin_default() {
        let (private, public) = orbiters_update::generate_key().unwrap();
        let mut policy = channels::Policy::fallback();
        assert_eq!(initial_policy(Ok(None), &public).unwrap(), policy);
        policy.serial += 1;
        let bytes = serde_json::to_vec(&channels::SignedPolicy::sign(&policy, &private).unwrap()).unwrap();
        assert_eq!(initial_policy(Ok(Some(bytes.clone())), &public).unwrap(), policy);
        let (_, other) = orbiters_update::generate_key().unwrap();
        assert!(initial_policy(Ok(Some(bytes)), &other).is_err());
        assert!(initial_policy(Ok(Some(b"{}".to_vec())), &public).is_err());
        let denied = initial_policy(Err(anyhow::anyhow!("access denied")), &public).unwrap_err();
        assert_eq!(denied.to_string(), "access denied");
    }

    /// 0.3.12 and the 0.3.13-dev builds are simulated by their own rule (stable.json alone), the nightlies by `choose`.
    #[test]
    fn builds_from_before_channels_are_told_apart() {
        for old in ["0.2.0", "0.3.12", "0.3.13-dev.1", "0.3.13-dev.68"] {
            assert!(before_channels(old), "{old}");
        }
        for new in ["0.3.13-nightly.69", "0.3.13-nightly.72", "0.3.13", "0.3.14-nightly.1"] {
            assert!(!before_channels(new), "{new}");
        }
    }
}
