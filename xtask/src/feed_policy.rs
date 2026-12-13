//! `cargo xtask channels`: the feed's signed channel policy (`<feed>/channels.json`, `orbiters_update::channels`): the
//! channel of installs that chose none, and the kill switch for a bad build.
//!
//! ```text
//! cargo xtask channels                                   what the feed says now
//! cargo xtask channels --default stable                  installs that chose no channel follow stable from their next look
//! cargo xtask channels --withdraw 0.3.13-nightly.71 --back-to 0.3.13-nightly.70 --channel nightly
//!                                                        no install takes .71; nightly.json names .70 again (its file
//!                                                        archived at publishing); installs on .71 are offered .70
//! cargo xtask channels --restore 0.3.13-nightly.71       takes it off the withdrawn list
//! ... --to <folder>                                      on a feed folder on this computer instead (a dry run)
//! ```
//!
//! Every change is signed with the release key and goes out as one file, uploaded under a temporary name and renamed,
//! like a release file. A release file put back is the one made when that version was published: nothing is signed
//! again to go back.

use crate::{output, private_key, publish, Config};
use anyhow::Context as _;
use orbiters_update::channels::{self, Policy, SignedPolicy};
use std::path::PathBuf;
use std::process::Command;

/// Where the policy is read and written: production's downloads folder (over SSH, as `publish`), or a folder here.
enum Feed {
    Server { host: String, remote: String },
    Folder(PathBuf),
}

impl Feed {
    fn read(&self, relative: &str) -> anyhow::Result<Option<Vec<u8>>> {
        match self {
            Feed::Folder(dir) => match std::fs::read(dir.join(relative)) {
                Ok(bytes) => Ok(Some(bytes)),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(e) => Err(e).with_context(|| dir.join(relative).display().to_string()),
            },
            Feed::Server { host, remote } => {
                let path = format!("{remote}/{relative}");
                // A file that is not there says so on its own line, which nothing else prints; any other failure (ssh, a
                // file that cannot be read) is an error, never "none" (that would write over its withdrawals: review CH-07).
                let text = output(Command::new("ssh").args(["-o", "BatchMode=yes", host, &format!("if [ -e {q} ]; then cat {q}; else echo __NONE__; fi", q = quote(&path))]))?;
                Ok((text.trim() != "__NONE__").then(|| text.into_bytes()))
            }
        }
    }

    /// Writes `bytes` at `relative`, through a temporary name.
    fn write(&self, relative: &str, bytes: &[u8]) -> anyhow::Result<()> {
        let local = std::env::temp_dir().join(format!("orbiters-feed-{}-{}", std::process::id(), relative.replace('/', "_")));
        std::fs::write(&local, bytes)?;
        let result = match self {
            Feed::Folder(dir) => {
                let to = dir.join(relative);
                std::fs::create_dir_all(to.parent().unwrap_or(dir))?;
                let part = to.with_extension("json.part");
                std::fs::copy(&local, &part).and_then(|_| std::fs::rename(&part, &to)).with_context(|| to.display().to_string()).map(drop)
            }
            Feed::Server { host, remote } => publish::upload(host, &local, &format!("{remote}/{relative}"), None),
        };
        let _ = std::fs::remove_file(&local);
        result
    }

    fn named(&self) -> String {
        match self {
            Feed::Folder(dir) => dir.display().to_string(),
            Feed::Server { host, remote } => format!("{host}:{remote}"),
        }
    }
}

fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// What `cargo xtask channels` was asked.
#[derive(Debug, Default, PartialEq)]
pub struct Asked {
    pub default: Option<String>,
    pub withdraw: Option<String>,
    pub restore: Option<String>,
    pub back_to: Option<String>,
    pub channel: Option<String>,
    pub to: Option<PathBuf>,
}

/// The policy with what was asked applied, or why it cannot be.
pub fn apply(mut policy: Policy, asked: &Asked) -> anyhow::Result<Policy> {
    if let Some(default) = &asked.default {
        anyhow::ensure!(channels::is_channel(default), "{default} is no channel: nightly or stable");
        policy.default_channel = default.clone();
    }
    if let Some(version) = &asked.withdraw {
        anyhow::ensure!(semver::Version::parse(version).is_ok(), "{version} is not a version");
        if !policy.is_withdrawn(version) {
            policy.withdrawn.push(version.clone());
        }
    }
    if let Some(version) = &asked.restore {
        policy.withdrawn.retain(|w| w != version);
        // Its replacements on every platform go with it.
        policy.back_to.retain(|key, _| key != version && !key.ends_with(&format!("/{version}")));
    }
    if let Some(good) = &asked.back_to {
        let bad = asked.withdraw.as_ref().context("--back-to names the replacement of the version --withdraw takes back")?;
        anyhow::ensure!(!policy.is_withdrawn(good), "{good} is withdrawn itself: no install would take it");
        anyhow::ensure!(orbiters_update::is_newer(bad, good), "{good} is not older than {bad}");
        // Only this platform's: the build each platform's installs go back to is the one its own feed names.
        policy.back_to.insert(Policy::back_to_key(orbiters_update::PLATFORM_FOLDER, bad), good.clone());
    }
    Ok(policy)
}

/// Whether `policy` is to be signed and written: it changes the feed's, or the feed has none yet. Asking a feed with none for
/// the built-in default writes serial 1, from which every install counts (rehearsal: `channels --default nightly` on a
/// feed without one wrote nothing, and the checklist's "serial 1" never came).
fn needs_writing(had_one: bool, current: &Policy, policy: &Policy) -> bool {
    !had_one || policy != current
}

pub fn run(config: &Config, asked: &Asked) -> anyhow::Result<()> {
    let feed = match &asked.to {
        Some(dir) => Feed::Folder(dir.clone()),
        None => Feed::Server { host: config.host(), remote: config.remote_dir() },
    };
    let key = orbiters_update::public_key().context("this build of xtask has no release key (crates/orbiters-update/update-key.pub)")?;
    let had_one = feed.read(channels::POLICY_FILE)?.is_some();
    let current = match feed.read(channels::POLICY_FILE)? {
        Some(bytes) => SignedPolicy::open(&bytes, &key).with_context(|| format!("{}/{} cannot be read", feed.named(), channels::POLICY_FILE))?,
        None => {
            println!("{} has no {} yet: installs follow their built-in default, {}.", feed.named(), channels::POLICY_FILE, channels::DEFAULT_CHANNEL);
            Policy::fallback()
        }
    };
    println!("Now (serial {}): installs that chose no channel follow {}; withdrawn: {:?}; back to: {:?}.", current.serial, current.default_channel, current.withdrawn, current.back_to);
    let asked_anything = asked.default.is_some() || asked.withdraw.is_some() || asked.restore.is_some() || asked.back_to.is_some();
    if !asked_anything {
        return Ok(());
    }
    let mut policy = apply(current.clone(), asked)?;
    // The release file goes back first: from then on no new install takes the bad build, and the policy that follows tells
    // those that took it to go back to the good one.
    if let Some(good) = &asked.back_to {
        let channel = asked.channel.clone().context("--back-to needs --channel <nightly|stable>")?;
        publish::fits(good, &channel)?;
        let platform = orbiters_update::PLATFORM_FOLDER;
        let archived = format!("{platform}{good}/{channel}.json");
        let bytes = feed.read(&archived)?.with_context(|| format!("{}/{archived} is not there: only versions published since the channels keep their release file", feed.named()))?;
        let release = orbiters_update::SignedRelease::open(&bytes, &key, &channel).with_context(|| format!("{archived} is not {good}'s signed release of {channel}"))?;
        anyhow::ensure!(release.version == *good, "{archived} names {}, not {good}", release.version);
        feed.write(&format!("{platform}{channel}.json"), &bytes)?;
        println!("{channel}.json names {good} again (its release file of {}).", release.released);
        if channel == channels::NIGHTLY {
            println!("While the website holds nightly installs on a version (Admin → N4N0, Nightly offered to users), it serves that version's file instead: choose {good} there, or turn automatic back on.");
        }
    }
    if needs_writing(had_one, &current, &policy) {
        // One more than the policy it replaces: installs never take one of a lower serial (review CH-03).
        policy.serial = current.serial + 1;
        policy.issued = time::OffsetDateTime::now_utc().format(&time::format_description::well_known::Rfc3339)?;
        let signed = SignedPolicy::sign(&policy, &private_key(config)?)?;
        feed.write(channels::POLICY_FILE, &serde_json::to_vec_pretty(&signed)?)?;
        // As an app reads it.
        let back = SignedPolicy::open(&feed.read(channels::POLICY_FILE)?.context("the policy just written is not there")?, &key)?;
        anyhow::ensure!(back == policy, "{}/{} does not read back as written", feed.named(), channels::POLICY_FILE);
    }
    println!(
        "From the next look of each install (within 30 minutes), serial {}: installs that chose no channel follow {}; withdrawn: {:?}; back to: {:?}.",
        policy.serial, policy.default_channel, policy.withdrawn, policy.back_to
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_policy_is_written_even_when_it_asks_for_the_built_in_default() {
        let fallback = Policy::fallback();
        assert!(needs_writing(false, &fallback, &fallback.clone()), "a feed with none gets serial 1");
        assert!(!needs_writing(true, &fallback, &fallback.clone()), "the same policy again: nothing to write");
    }

    #[test]
    fn the_default_flips_and_versions_are_withdrawn_and_restored() {
        let p = Policy::fallback();
        let flipped = apply(p.clone(), &Asked { default: Some("stable".into()), ..Default::default() }).unwrap();
        assert_eq!(flipped.default_channel, "stable");
        assert!(apply(p.clone(), &Asked { default: Some("beta".into()), ..Default::default() }).is_err());
        let pulled = apply(p.clone(), &Asked { withdraw: Some("0.3.13-nightly.71".into()), ..Default::default() }).unwrap();
        assert!(pulled.is_withdrawn("0.3.13-nightly.71"));
        let twice = apply(pulled.clone(), &Asked { withdraw: Some("0.3.13-nightly.71".into()), ..Default::default() }).unwrap();
        assert_eq!(twice.withdrawn.len(), 1);
        let restored = apply(pulled.clone(), &Asked { restore: Some("0.3.13-nightly.71".into()), ..Default::default() }).unwrap();
        assert!(restored.withdrawn.is_empty());
        assert!(apply(pulled.clone(), &Asked { withdraw: Some("0.3.13-nightly.72".into()), back_to: Some("0.3.13-nightly.71".into()), ..Default::default() }).is_err(), "back to a withdrawn one");
        assert!(apply(p.clone(), &Asked { back_to: Some("0.3.13-nightly.70".into()), ..Default::default() }).is_err(), "back to, for no withdrawal");
        assert!(apply(p.clone(), &Asked { withdraw: Some("0.3.13-nightly.70".into()), back_to: Some("0.3.13-nightly.71".into()), ..Default::default() }).is_err(), "not older");
        // Review CH-03: the replacement is named in the signed policy, for this platform, and goes with a restore.
        let named = apply(p.clone(), &Asked { withdraw: Some("0.3.13-nightly.71".into()), back_to: Some("0.3.13-nightly.70".into()), ..Default::default() }).unwrap();
        assert_eq!(named.back_to_for("0.3.13-nightly.71"), Some("0.3.13-nightly.70"));
        let mut both = named.clone();
        both.back_to.insert(Policy::back_to_key("macos/", "0.3.13-nightly.71"), "0.3.13-nightly.69".into());
        let restored = apply(both, &Asked { restore: Some("0.3.13-nightly.71".into()), ..Default::default() }).unwrap();
        assert!(restored.back_to.is_empty() && restored.withdrawn.is_empty());
    }
}
