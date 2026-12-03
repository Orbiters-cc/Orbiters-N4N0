//! The two update channels, both served from production's feed (CHANNELS.md, batch 1203):
//!
//! - [`STABLE`](crate::STABLE): the releases everyone could rely on, `X.Y.Z`;
//! - [`NIGHTLY`]: new builds as they are made, `X.Y.Z-nightly.N` (and the `X.Y.Z-dev.N` of before, which order below
//!   them: `dev` < `nightly`).
//!
//! An install either chose its channel (in the setup or in Settings › Updates: [`InstallRecord::channel_chosen`](crate::InstallRecord))
//! or follows the default, which the feed's signed [`Policy`] (`<feed>/channels.json`) names, and [`DEFAULT_CHANNEL`]
//! when it cannot be read. The same policy lists withdrawn versions: no install takes one, and an install that runs one
//! is offered the newest good release of its channel even though it is older ([`choose`]).
//!
//! A nightly install also hears of stable releases (it takes whichever is newer: never stuck behind stable); a stable
//! install only ever reads `stable.json`, whose signed release must say `stable`, and takes no version with a pre-release
//! part from it either.

use crate::Release;
use serde::{Deserialize, Serialize};

/// New builds as they are made.
pub const NIGHTLY: &str = "nightly";
/// The channel an install that chose none follows when the feed's [`Policy`] cannot be read. The policy decides
/// otherwise (`cargo xtask channels --default <channel>`): this is only the fallback, and the setup's preselection.
pub const DEFAULT_CHANNEL: &str = NIGHTLY;
/// The pre-release word of nightly versions: `0.3.13-nightly.68`.
pub const NIGHTLY_PRE: &str = "nightly";
/// Before nightly builds were public, the development builds' (`0.3.13-dev.67`): still nightly versions.
pub const DEV_PRE: &str = "dev";
/// The feed's file of the [`Policy`], beside `<channel>.json` (at the feed's root, for every platform).
pub const POLICY_FILE: &str = "channels.json";

/// The format of what the app keeps (settings, sign-ins, libraries) that a build can read. A release whose
/// [`Release::data_format`] is lower cannot read what a build of this format wrote: switching to it (a downgrade) is
/// refused. Bump it in the build that first writes something an older build would misread or lose, never otherwise.
/// Releases from before it existed say 0.
pub const DATA_FORMAT: u32 = 1;

/// The channels there are, in the order Settings shows them.
pub const CHANNELS: [&str; 2] = [NIGHTLY, crate::STABLE];

/// Whether `channel` is one an install may follow.
pub fn is_channel(channel: &str) -> bool {
    CHANNELS.contains(&channel)
}

/// Whether `version` is a nightly build's: a pre-release part `nightly.<n>` (or the `dev.<n>` of before). Read from
/// the parsed version: `1.0.0+build-nightly.1` is the stable 1.0.0.
pub fn is_nightly_version(version: &str) -> bool {
    semver::Version::parse(version).is_ok_and(|v| {
        let pre = v.pre.as_str();
        [NIGHTLY_PRE, DEV_PRE].iter().any(|word| pre.strip_prefix(word).and_then(|n| n.strip_prefix('.')).is_some_and(|n| n.parse::<u64>().is_ok()))
    })
}

/// Whether `version` is a stable one: a version without a pre-release part.
pub fn is_stable_version(version: &str) -> bool {
    semver::Version::parse(version).is_ok_and(|v| v.pre.is_empty())
}

/// What the feed says to every install: the default channel of those that chose none, and the versions taken back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Policy {
    /// Always [`PRODUCT`](crate::PRODUCT).
    pub product: String,
    /// The channel of installs that chose none.
    pub default_channel: String,
    /// Versions no install may take; an install that runs one is offered its channel's newest good release.
    #[serde(default)]
    pub withdrawn: Vec<String>,
    /// When it was signed (UTC, RFC 3339).
    #[serde(default)]
    pub issued: String,
}

impl Policy {
    /// The policy of a feed that has none: [`DEFAULT_CHANNEL`], nothing withdrawn.
    pub fn fallback() -> Self {
        Self { product: crate::PRODUCT.into(), default_channel: DEFAULT_CHANNEL.into(), withdrawn: Vec::new(), issued: String::new() }
    }

    pub fn is_withdrawn(&self, version: &str) -> bool {
        self.withdrawn.iter().any(|w| w == version)
    }
}

/// A [`Policy`] as published: its JSON, exactly the bytes signed, and the Ed25519 signature of them, with the release key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedPolicy {
    pub policy: String,
    /// Base64.
    pub signature: String,
}

#[cfg(feature = "signing")]
impl SignedPolicy {
    /// Signs `policy` with the release key's private half.
    pub fn sign(policy: &Policy, private_key: &[u8]) -> anyhow::Result<Self> {
        use base64::Engine as _;
        let pair = ring::signature::Ed25519KeyPair::from_pkcs8(private_key).map_err(|e| anyhow::anyhow!("not an Ed25519 private key: {e}"))?; // i18n: not shown (release signing, run by `cargo xtask`)
        let json = serde_json::to_string_pretty(policy)?;
        let signature = pair.sign(json.as_bytes());
        Ok(Self { policy: json, signature: base64::engine::general_purpose::STANDARD.encode(signature.as_ref()) })
    }

    /// The policy in a published file, once its signature checks out against `key`, it is of [`PRODUCT`](crate::PRODUCT)
    /// and its default is a channel there is.
    pub fn open(bytes: &[u8], key: &[u8; 32]) -> anyhow::Result<Policy> {
        use anyhow::Context as _;
        use base64::Engine as _;
        let signed: SignedPolicy = serde_json::from_slice(bytes).context("not a signed channel policy")?; // i18n: not shown (a log line)
        let signature = base64::engine::general_purpose::STANDARD.decode(signed.signature.trim()).context("the signature is not Base64")?; // i18n: not shown (a log line)
        ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, key)
            .verify(signed.policy.as_bytes(), &signature)
            .map_err(|_| anyhow::anyhow!("the channel policy is not signed with Orbiters' release key"))?; // i18n: not shown (a log line)
        let policy: Policy = serde_json::from_str(&signed.policy).context("the signed channel policy cannot be read")?; // i18n: not shown (a log line)
        anyhow::ensure!(policy.product == crate::PRODUCT, "the channel policy is of {}, not Orbiters - N4N0", policy.product); // i18n: not shown (a log line)
        anyhow::ensure!(is_channel(&policy.default_channel), "the channel policy's default, {:?}, is no channel", policy.default_channel); // i18n: not shown (a log line)
        Ok(policy)
    }
}

/// The channel an install follows: the one it chose, else the policy's default.
pub fn effective_channel(recorded: &str, chosen: bool, policy: &Policy) -> String {
    if chosen && is_channel(recorded) {
        recorded.to_string()
    } else {
        policy.default_channel.clone()
    }
}

/// The channel files an install of `channel` reads: a nightly install hears of stable releases too.
pub fn feeds_of(channel: &str) -> &'static [&'static str] {
    if channel == NIGHTLY {
        &[NIGHTLY, crate::STABLE]
    } else {
        &[crate::STABLE]
    }
}

/// What an install does with the releases its channel's files gave.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    /// Nothing newer (or nothing at all).
    Stay,
    /// A newer release: downloaded and offered, as every update.
    Update(Release),
    /// This version was withdrawn: the channel's newest good release, older, offered in its place.
    Rollback(Release),
    /// This version was withdrawn, and the good release would not read what this one wrote: the person is told why and
    /// stays until a fixed build comes.
    RollbackRefused(Release, String),
}

/// What an install of `channel` running `current` (whose data is of `format`) does, with the releases its channel's
/// files gave (`offered`: one per file read, in any order) and the feed's `policy`:
/// - a stable install takes only stable versions, from `stable.json` alone;
/// - no install takes a withdrawn version;
/// - the newest of what is left, when newer than `current`, is the update;
/// - when `current` is withdrawn, that newest (older) release is offered in its place, unless it is of an older data
///   format ([`downgrade`]).
pub fn choose(channel: &str, current: &str, format: u32, offered: &[Release], policy: &Policy) -> Choice {
    let best = offered
        .iter()
        .filter(|r| feeds_of(channel).contains(&r.channel.as_str()))
        .filter(|r| if channel == NIGHTLY { true } else { is_stable_version(&r.version) })
        .filter(|r| !policy.is_withdrawn(&r.version))
        .filter(|r| semver::Version::parse(&r.version).is_ok())
        .max_by(|a, b| semver::Version::parse(&a.version).unwrap().cmp(&semver::Version::parse(&b.version).unwrap()));
    let Some(best) = best else { return Choice::Stay };
    if crate::is_newer(&best.version, current) {
        return Choice::Update(best.clone());
    }
    if policy.is_withdrawn(current) && best.version != current {
        return match downgrade(best, format) {
            Ok(()) => Choice::Rollback(best.clone()),
            Err(why) => Choice::RollbackRefused(best.clone(), why),
        };
    }
    Choice::Stay
}

/// Whether a build of data format `format` may be replaced by the older `target` (switching channel to install the latest
/// stable now, or a rollback): only when `target` reads the same format or a newer one. What a newer build wrote in a
/// format the older reads is kept; fields it does not know are dropped when it saves them again, which is why the app
/// keeps a copy of its settings first.
pub fn downgrade(target: &Release, format: u32) -> Result<(), String> {
    if target.data_format >= format {
        Ok(())
    } else {
        Err(orbiters_i18n::tr!(
            "{version} cannot read what this build keeps (its settings and sign-ins are of a newer format): installing it would lose them. Stay on this build until the new version comes.",
            version = target.version
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Artifact, PRODUCT, STABLE};

    fn release(channel: &str, version: &str, format: u32) -> Release {
        Release {
            product: PRODUCT.into(),
            channel: channel.into(),
            version: version.into(),
            released: String::new(),
            commit: String::new(),
            notes: String::new(),
            installer: Artifact { url: format!("{version}/OrbitersSetup-{version}.exe"), sha256: "0".repeat(64), size: 1 },
            data_format: format,
        }
    }

    fn policy(default: &str, withdrawn: &[&str]) -> Policy {
        Policy { default_channel: default.into(), withdrawn: withdrawn.iter().map(|w| w.to_string()).collect(), ..Policy::fallback() }
    }

    #[test]
    fn versions_order_across_the_rename_and_the_stable_releases() {
        let order = ["0.3.12", "0.3.13-dev.1", "0.3.13-dev.67", "0.3.13-nightly.1", "0.3.13-nightly.68", "0.3.13", "0.3.14-nightly.1", "0.3.14"];
        for pair in order.windows(2) {
            assert!(crate::is_newer(pair[1], pair[0]), "{} after {}", pair[1], pair[0]);
            assert!(!crate::is_newer(pair[0], pair[1]), "{} not after {}", pair[0], pair[1]);
        }
        assert!(crate::is_newer("0.3.13-nightly.10", "0.3.13-nightly.9"), "numbers, not text");
        for nightly in ["0.3.13-nightly.68", "0.3.13-dev.67"] {
            assert!(is_nightly_version(nightly) && !is_stable_version(nightly), "{nightly}");
        }
        for not in ["0.3.13", "1.0.0+build-nightly.1", "0.3.13-beta.1", "0.3.13-nightly", "nightly"] {
            assert!(!is_nightly_version(not), "{not}");
        }
        assert!(is_stable_version("0.3.13") && is_stable_version("1.0.0+build-nightly.1") && !is_stable_version("0.3.13-beta.1"));
    }

    #[test]
    fn an_install_with_no_choice_follows_the_feed_and_a_choice_stays() {
        let to_nightly = policy(NIGHTLY, &[]);
        let to_stable = policy(STABLE, &[]);
        // An install from before the channels (its record says stable, chosen by nobody) follows the default.
        assert_eq!(effective_channel(STABLE, false, &to_nightly), NIGHTLY);
        assert_eq!(effective_channel(STABLE, false, &to_stable), STABLE);
        // Flipping the default moves every install that chose nothing, and none that chose.
        assert_eq!(effective_channel(NIGHTLY, true, &to_stable), NIGHTLY);
        assert_eq!(effective_channel(STABLE, true, &to_nightly), STABLE);
        // A record naming no channel there is follows the default even if "chosen".
        assert_eq!(effective_channel("beta", true, &to_stable), STABLE);
        assert_eq!(Policy::fallback().default_channel, DEFAULT_CHANNEL);
        assert_eq!(DEFAULT_CHANNEL, NIGHTLY, "nightly for everyone, for now (the owner, 2026-12-03)");
    }

    #[test]
    fn a_stable_install_never_takes_a_nightly() {
        let none = policy(NIGHTLY, &[]);
        let nightly = release(NIGHTLY, "0.3.13-nightly.70", 1);
        let stable = release(STABLE, "0.3.12", 0);
        assert_eq!(choose(STABLE, "0.3.12", 1, &[nightly.clone(), stable.clone()], &none), Choice::Stay);
        // Even a nightly version signed as a stable release (a mistake at publishing) is not taken.
        let mislabelled = release(STABLE, "0.3.13-nightly.70", 1);
        assert_eq!(choose(STABLE, "0.3.12", 1, &[mislabelled], &none), Choice::Stay);
        assert_eq!(choose(STABLE, "0.3.11", 1, &[nightly, stable.clone()], &none), Choice::Update(stable));
    }

    #[test]
    fn a_nightly_install_takes_the_newer_of_nightly_and_stable() {
        let none = policy(NIGHTLY, &[]);
        let nightly = release(NIGHTLY, "0.3.13-nightly.70", 1);
        let stable = release(STABLE, "0.3.13", 1);
        assert_eq!(choose(NIGHTLY, "0.3.13-nightly.69", 1, &[nightly.clone()], &none), Choice::Update(nightly.clone()));
        // Stable came out after the last nightly: the nightly install is not left behind.
        assert_eq!(choose(NIGHTLY, "0.3.13-nightly.70", 1, &[nightly.clone(), stable.clone()], &none), Choice::Update(stable.clone()));
        assert_eq!(choose(NIGHTLY, "0.3.13", 1, &[nightly.clone(), stable], &none), Choice::Stay);
        // A stable install switched to nightly (from 0.3.12) takes the nightly at once.
        assert_eq!(choose(NIGHTLY, "0.3.12", 1, &[nightly.clone(), release(STABLE, "0.3.12", 0)], &none), Choice::Update(nightly));
        // The development builds of before update to nightly ones.
        assert!(matches!(choose(NIGHTLY, "0.3.13-dev.67", 1, &[release(NIGHTLY, "0.3.13-nightly.68", 1)], &none), Choice::Update(_)));
    }

    #[test]
    fn switching_to_stable_stays_until_stable_catches_up_or_downgrades_only_to_a_format_it_reads() {
        let none = policy(NIGHTLY, &[]);
        let old_stable = release(STABLE, "0.3.12", 0);
        // Switched to stable on a nightly newer than stable: nothing happens until stable is newer.
        assert_eq!(choose(STABLE, "0.3.13-nightly.70", 1, &[old_stable.clone()], &none), Choice::Stay);
        let caught_up = release(STABLE, "0.3.13", 1);
        assert_eq!(choose(STABLE, "0.3.13-nightly.70", 1, &[caught_up.clone()], &none), Choice::Update(caught_up.clone()));
        // "Install the latest stable now": refused for a release of an older data format, allowed otherwise.
        assert!(downgrade(&old_stable, DATA_FORMAT).is_err());
        assert!(downgrade(&release(STABLE, "0.3.13", DATA_FORMAT), DATA_FORMAT).is_ok());
        assert!(downgrade(&release(STABLE, "0.3.13", DATA_FORMAT + 1), DATA_FORMAT).is_ok());
    }

    #[test]
    fn a_withdrawn_version_is_never_taken_and_its_installs_go_back() {
        let bad = release(NIGHTLY, "0.3.13-nightly.71", 1);
        let good = release(NIGHTLY, "0.3.13-nightly.70", 1);
        let pulled = policy(NIGHTLY, &["0.3.13-nightly.71"]);
        // Not taken, even while a feed still names it (a cache).
        assert_eq!(choose(NIGHTLY, "0.3.13-nightly.70", 1, &[bad.clone()], &pulled), Choice::Stay);
        assert_eq!(choose(NIGHTLY, "0.3.13-nightly.69", 1, &[bad.clone(), good.clone()], &pulled), Choice::Update(good.clone()));
        // Installs that took it are offered the good one, older.
        assert_eq!(choose(NIGHTLY, "0.3.13-nightly.71", 1, &[good.clone()], &pulled), Choice::Rollback(good.clone()));
        // Unless it would not read their data.
        let newer_format = 2;
        assert!(matches!(choose(NIGHTLY, "0.3.13-nightly.71", newer_format, &[good.clone()], &pulled), Choice::RollbackRefused(..)));
        // A fixed build after it is an ordinary update.
        let fixed = release(NIGHTLY, "0.3.13-nightly.72", 1);
        assert_eq!(choose(NIGHTLY, "0.3.13-nightly.71", 1, &[good, fixed.clone()], &pulled), Choice::Update(fixed));
        // A stable install on a withdrawn stable goes back to the previous stable.
        let pulled_stable = policy(NIGHTLY, &["0.3.14"]);
        assert_eq!(choose(STABLE, "0.3.14", 1, &[release(STABLE, "0.3.13", 1)], &pulled_stable), Choice::Rollback(release(STABLE, "0.3.13", 1)));
    }

    #[cfg(feature = "signing")]
    #[test]
    fn the_policy_is_signed_and_names_a_channel() {
        let (private, public) = crate::generate_key().unwrap();
        let signed = SignedPolicy::sign(&policy(STABLE, &["0.3.13-nightly.71"]), &private).unwrap();
        let bytes = serde_json::to_vec(&signed).unwrap();
        let opened = SignedPolicy::open(&bytes, &public).unwrap();
        assert_eq!((opened.default_channel.as_str(), opened.is_withdrawn("0.3.13-nightly.71")), (STABLE, true));
        let (_, other) = crate::generate_key().unwrap();
        assert!(SignedPolicy::open(&bytes, &other).is_err(), "another key");
        let tampered = String::from_utf8(bytes.clone()).unwrap().replace("stable", "nightly");
        assert!(SignedPolicy::open(tampered.as_bytes(), &public).is_err(), "changed after signing");
        let nowhere = SignedPolicy::sign(&policy("beta", &[]), &private).unwrap();
        assert!(SignedPolicy::open(&serde_json::to_vec(&nowhere).unwrap(), &public).is_err(), "a default that is no channel");
        // A release file is no policy, and the reverse.
        let release = crate::SignedRelease::sign(&release(STABLE, "0.3.13", 1), &private).unwrap();
        assert!(SignedPolicy::open(&serde_json::to_vec(&release).unwrap(), &public).is_err());
        assert!(crate::SignedRelease::open(&bytes, &public, STABLE).is_err());
    }
}
