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
/// Releases from before it existed say 0. 2 (batch 1204): Social files can hold Orbiters messages, which a build of 1 cannot
/// read: it would start an empty history and write it over the whole account's (review 1204 #6).
pub const DATA_FORMAT: u32 = 2;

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
    /// Versions no install may take.
    #[serde(default)]
    pub withdrawn: Vec<String>,
    /// The build that the installs of a withdrawn version go back to, per platform: `"<PLATFORM_FOLDER><withdrawn>"` →
    /// that build's version (`cargo xtask channels --withdraw V --back-to W`). Without one, an install on a withdrawn
    /// version goes back to nothing and waits for a fixed build: no older build is ever installed that the signed policy
    /// did not name (review CH-03).
    #[serde(default)]
    pub back_to: std::collections::BTreeMap<String, String>,
    /// One more at every policy signed. An install keeps the last policy it accepted and never takes one of a lower
    /// serial (an old file served again), nor another of the same serial ([`continue_policy`]).
    #[serde(default)]
    pub serial: u64,
    /// When it was signed (UTC, RFC 3339).
    #[serde(default)]
    pub issued: String,
}

impl Policy {
    /// The policy of a feed that has none: [`DEFAULT_CHANNEL`], nothing withdrawn.
    pub fn fallback() -> Self {
        Self {
            product: crate::PRODUCT.into(),
            default_channel: DEFAULT_CHANNEL.into(),
            withdrawn: Vec::new(),
            back_to: Default::default(),
            serial: 0,
            issued: String::new(),
        }
    }

    pub fn is_withdrawn(&self, version: &str) -> bool {
        self.withdrawn.iter().any(|w| w == version)
    }

    /// The key of `withdrawn`'s replacement on this platform in [`back_to`](Self::back_to).
    pub fn back_to_key(platform_folder: &str, withdrawn: &str) -> String {
        format!("{platform_folder}{withdrawn}")
    }

    /// The build the installs of `withdrawn` go back to on this platform, when the policy names one.
    pub fn back_to_for(&self, withdrawn: &str) -> Option<&str> {
        self.back_to.get(&Self::back_to_key(crate::PLATFORM_FOLDER, withdrawn)).map(String::as_str)
    }
}

/// Safe diagnostic categories. No URL, downloaded text or signature is included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PolicyFailure { Address, Status(u16), Headers, Body, Envelope, SignatureEncoding, Signature, Contents, Product, Channel }

impl PolicyFailure {
    pub fn reason(self) -> &'static str {
        match self {
            Self::Address => "address refused", Self::Status(_) | Self::Headers => "response refused", Self::Body => "body unreadable", // i18n: not shown (diagnostics only)
            Self::Envelope => "malformed envelope", Self::SignatureEncoding => "signature encoding", // i18n: not shown (diagnostics only)
            Self::Signature => "invalid signature", Self::Contents => "malformed policy", // i18n: not shown (diagnostics only)
            Self::Product => "wrong product", Self::Channel => "invalid default channel", // i18n: not shown (diagnostics only)
        }
    }

    /// The HTTP status of an answer that was none of the feed's.
    pub fn status(self) -> Option<u16> {
        match self { Self::Status(status) => Some(status), _ => None }
    }
}

/// What asking the feed for its policy gave.
#[derive(Clone, Debug)]
pub enum Fetched {
    /// A policy whose signature checked out, and the file's bytes (kept as they are).
    Signed { policy: Policy, bytes: Vec<u8> },
    /// The feed has none (404).
    Missing,
    /// It could not be read, or did not check out.
    Failed(PolicyFailure, String),
    /// No answer came (this computer offline, a timeout, the server restarting: a 5xx): what to do is [`Fetched::Failed`]'s,
    /// and the log need not report it (production 12-12..12-14: "updates: the channel policy: …" as warnings).
    Unreached(String),
}

/// The policy an install goes by after asking the feed, from the one it accepted last (`remembered`, its own copy) and
/// what the feed answered now. Returns it, and the bytes to remember when it is a new one:
/// - a signed policy of a higher serial than the remembered one is taken (and remembered);
/// - one of a lower serial (an old file served again), or of the same serial with other contents, is not: the
///   remembered one stays;
/// - a feed that cannot be read or has no policy leaves the remembered one, withdrawals included; with none remembered,
///   a feed without a policy gives the built-in [`Policy::fallback`], and one that cannot be read gives an error: the
///   install does not update this time (and asks again later).
pub fn continue_policy(remembered: Option<Policy>, fetched: Fetched) -> Result<(Policy, Option<Vec<u8>>), String> {
    match (remembered, fetched) {
        (Some(known), Fetched::Signed { policy, bytes }) => {
            if policy.serial > known.serial || (policy.serial == known.serial && policy == known) {
                let new = policy != known;
                Ok((policy, new.then_some(bytes)))
            } else {
                Ok((known, None))
            }
        }
        (None, Fetched::Signed { policy, bytes }) => Ok((policy, Some(bytes))),
        (Some(known), Fetched::Missing | Fetched::Failed(_, _) | Fetched::Unreached(_)) => Ok((known, None)),
        (None, Fetched::Missing) => Ok((Policy::fallback(), None)),
        (None, Fetched::Failed(_, why) | Fetched::Unreached(why)) => Err(why),
    }
}

/// Why a downloaded build is installed: what [`authorize`] checks it against when it is handed to the setup.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Purpose {
    /// A newer build of the channel.
    #[default]
    Update,
    /// The build the policy names in place of the withdrawn one running.
    Rollback,
    /// "Install Stable now": the latest stable, older than the nightly running, chosen on the Stable channel.
    Stable,
}

/// What an install is, for [`authorize`].
#[derive(Clone, Copy, Debug)]
pub struct Install<'a> {
    /// The version running.
    pub current: &'a str,
    /// Its data format ([`DATA_FORMAT`]).
    pub format: u32,
    /// The channel it follows now (chosen, else the policy's default).
    pub channel: &'a str,
    /// Whether that channel was chosen (Settings or the setup).
    pub chosen: bool,
    /// The policy it goes by ([`continue_policy`]).
    pub policy: &'a Policy,
}

/// Whether `release`, downloaded for `purpose`, may replace the install `at` now. Asked when it is downloaded AND at
/// every hand-over to the setup (the restart, a restart deferred until work ends, the next start), with the channel and
/// the policy as they are then: a channel switched, a build withdrawn or an environment changed since the download drops
/// it (review CH-02, CH-04).
/// - its channel must be one the install's channel reads, and a stable install takes stable versions only;
/// - never a withdrawn version;
/// - never a build that reads an older data format than this one's (CH-05: newer-numbered ones included);
/// - a newer version is an update; an older one only as the rollback the policy names for the withdrawn version running,
///   or as the stable chosen on the Stable channel.
pub fn authorize(release: &Release, purpose: Purpose, at: &Install) -> Result<(), String> {
    let stable_only = at.channel != NIGHTLY;
    if !feeds_of(at.channel).contains(&release.channel.as_str())
        || (stable_only && !is_stable_version(&release.version))
        || (release.channel == crate::STABLE && !is_stable_version(&release.version))
    {
        return Err(format!("{} ({}) is not of the {} channel this install follows", release.version, release.channel, at.channel)); // i18n: not shown (a log line)
    }
    if at.policy.is_withdrawn(&release.version) {
        return Err(format!("{} was withdrawn", release.version)); // i18n: not shown (a log line)
    }
    downgrade(release, at.format)?;
    if crate::is_newer(&release.version, at.current) {
        return Ok(());
    }
    if release.version == at.current {
        return Err(format!("{} is the version running", release.version)); // i18n: not shown (a log line)
    }
    match purpose {
        Purpose::Rollback if at.policy.is_withdrawn(at.current) && at.policy.back_to_for(at.current) == Some(release.version.as_str()) => Ok(()),
        Purpose::Stable if at.channel == crate::STABLE && at.chosen && release.channel == crate::STABLE => Ok(()),
        _ => Err(format!("{} is older than {} and nothing asks for it any more", release.version, at.current)), // i18n: not shown (a log line)
    }
}

/// On stable with a newer build: the latest stable release to offer as "Install Stable now", never a withdrawn one, nor a
/// nightly version a feed's `stable.json` carries for the installs from before channels (xtask `carry_old_installs`).
pub fn stable_behind<'a>(channel: &str, current: &str, offered: &'a [Release], policy: &Policy) -> Option<&'a Release> {
    if channel != crate::STABLE {
        return None;
    }
    offered.iter().find(|r| r.channel == crate::STABLE && is_stable_version(&r.version) && crate::is_newer(current, &r.version) && !policy.is_withdrawn(&r.version))
}

/// The policies an install accepted last, one per feed (`{feed: signed policy}`), in `store`: what [`continue_policy`]
/// starts from, and what a hand-over to the setup reads (without the network).
#[cfg(feature = "signing")]
pub fn remembered(store: &std::path::Path, feed: &str, key: &[u8; 32]) -> Option<Policy> {
    let all: std::collections::BTreeMap<String, serde_json::Value> = serde_json::from_slice(&std::fs::read(store).ok()?).ok()?;
    let bytes = serde_json::to_vec(all.get(feed)?).ok()?;
    SignedPolicy::open(&bytes, key).ok()
}

/// Remembers `bytes` (a signed policy that checked out) as `feed`'s in `store`, written whole or not at all.
#[cfg(feature = "signing")]
pub fn remember(store: &std::path::Path, feed: &str, bytes: &[u8]) -> std::io::Result<()> {
    let mut all: std::collections::BTreeMap<String, serde_json::Value> = std::fs::read(store).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    all.insert(feed.to_string(), serde_json::from_slice(bytes).map_err(std::io::Error::other)?);
    if let Some(dir) = store.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let part = store.with_extension("json.part");
    std::fs::write(&part, serde_json::to_vec_pretty(&all).map_err(std::io::Error::other)?)?;
    std::fs::rename(&part, store)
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
        Self::open_noting(bytes, key, &mut PolicyFailure::Envelope)
    }

    pub(crate) fn open_noting(bytes: &[u8], key: &[u8; 32], phase: &mut PolicyFailure) -> anyhow::Result<Policy> {
        use anyhow::Context as _;
        use base64::Engine as _;
        *phase = PolicyFailure::Envelope;
        let signed: SignedPolicy = serde_json::from_slice(bytes).context("not a signed channel policy")?; // i18n: not shown (a log line)
        *phase = PolicyFailure::SignatureEncoding;
        let signature = base64::engine::general_purpose::STANDARD.decode(signed.signature.trim()).context("the signature is not Base64")?; // i18n: not shown (a log line)
        *phase = PolicyFailure::Signature;
        ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, key)
            .verify(signed.policy.as_bytes(), &signature)
            .map_err(|_| anyhow::anyhow!("the channel policy is not signed with Orbiters' release key"))?; // i18n: not shown (a log line)
        *phase = PolicyFailure::Contents;
        let policy: Policy = serde_json::from_str(&signed.policy).context("the signed channel policy cannot be read")?; // i18n: not shown (a log line)
        *phase = PolicyFailure::Product;
        anyhow::ensure!(policy.product == crate::PRODUCT, "the channel policy is of {}, not Orbiters - N4N0", policy.product); // i18n: not shown (a log line)
        *phase = PolicyFailure::Channel;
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
/// - no install takes a withdrawn version, nor one that reads an older data format than `format`;
/// - the newest of what is left, when newer than `current`, is the update;
/// - when `current` is withdrawn, the build the policy names in its place on this platform ([`Policy::back_to_for`]),
///   when a feed offers it, unless it is of an older data format ([`downgrade`]); none named: stay until a fixed build.
pub fn choose(channel: &str, current: &str, format: u32, offered: &[Release], policy: &Policy) -> Choice {
    let fits = |r: &&Release| {
        feeds_of(channel).contains(&r.channel.as_str())
            && (channel == NIGHTLY || is_stable_version(&r.version))
            && (r.channel != crate::STABLE || is_stable_version(&r.version))
            && !policy.is_withdrawn(&r.version)
            && semver::Version::parse(&r.version).is_ok()
    };
    let best = offered
        .iter()
        .filter(fits)
        .filter(|r| r.data_format >= format)
        .max_by(|a, b| semver::Version::parse(&a.version).unwrap().cmp(&semver::Version::parse(&b.version).unwrap()));
    if let Some(best) = best.filter(|b| crate::is_newer(&b.version, current)) {
        return Choice::Update(best.clone());
    }
    if policy.is_withdrawn(current) {
        let named = policy.back_to_for(current);
        if let Some(back) = offered.iter().filter(fits).find(|r| Some(r.version.as_str()) == named && r.version != current) {
            return match downgrade(back, format) {
                Ok(()) => Choice::Rollback(back.clone()),
                Err(why) => Choice::RollbackRefused(back.clone(), why),
            };
        }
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

    /// The development feed's stable.json carries the newest nightly, signed for stable, for the installs from before
    /// channels (xtask `carry_old_installs`): builds with channels never take it, nor offer it as "Install Stable now".
    #[test]
    fn a_nightly_carried_in_stable_json_for_old_installs_is_never_taken_by_newer_builds() {
        let carried = release(STABLE, "0.3.13-nightly.71", DATA_FORMAT);
        let nightly = release(NIGHTLY, "0.3.13-nightly.71", DATA_FORMAT);
        let p = policy(NIGHTLY, &[]);
        assert_eq!(choose(STABLE, "0.3.13-nightly.70", DATA_FORMAT, std::slice::from_ref(&carried), &p), Choice::Stay);
        assert_eq!(stable_behind(STABLE, "0.3.14-nightly.1", std::slice::from_ref(&carried), &p), None, "not offered to go back to");
        let real = [release(STABLE, "0.3.13", DATA_FORMAT)];
        assert_eq!(stable_behind(STABLE, "0.3.14-nightly.1", &real, &p).map(|r| r.version.as_str()), Some("0.3.13"));
        assert_eq!(stable_behind(NIGHTLY, "0.3.14-nightly.1", &real, &p), None, "only an install on stable is offered it");
        let at = Install { current: "0.3.14-nightly.1", format: DATA_FORMAT, channel: STABLE, chosen: true, policy: &p };
        assert!(authorize(&carried, Purpose::Stable, &at).is_err());
        // A nightly install reads both files: the build named in nightly.json is the one taken.
        assert_eq!(choose(NIGHTLY, "0.3.13-nightly.70", DATA_FORMAT, &[nightly.clone(), carried], &p), Choice::Update(nightly));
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
        assert_eq!(choose(STABLE, "0.3.11", 0, &[nightly, stable.clone()], &none), Choice::Update(stable));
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

    /// `policy` with the replacement of `withdrawn` named on this platform.
    fn back(mut p: Policy, withdrawn: &str, to: &str) -> Policy {
        p.back_to.insert(Policy::back_to_key(crate::PLATFORM_FOLDER, withdrawn), to.into());
        p
    }

    #[test]
    fn a_withdrawn_version_is_never_taken_and_its_installs_go_back() {
        let bad = release(NIGHTLY, "0.3.13-nightly.71", 1);
        let good = release(NIGHTLY, "0.3.13-nightly.70", 1);
        let pulled = back(policy(NIGHTLY, &["0.3.13-nightly.71"]), "0.3.13-nightly.71", "0.3.13-nightly.70");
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
        let pulled_stable = back(policy(NIGHTLY, &["0.3.14"]), "0.3.14", "0.3.13");
        assert_eq!(choose(STABLE, "0.3.14", 1, &[release(STABLE, "0.3.13", 1)], &pulled_stable), Choice::Rollback(release(STABLE, "0.3.13", 1)));
    }

    /// Review CH-03: no older build is installed that the signed policy did not name for this platform.
    #[test]
    fn a_withdrawal_goes_back_only_to_the_build_the_policy_names_here() {
        let good = release(NIGHTLY, "0.3.13-nightly.70", 1);
        let older = release(NIGHTLY, "0.3.13-nightly.60", 1);
        let bare = policy(NIGHTLY, &["0.3.13-nightly.71"]);
        assert_eq!(choose(NIGHTLY, "0.3.13-nightly.71", 1, &[good.clone()], &bare), Choice::Stay, "withdrawn with no replacement: wait for a fixed build");
        let named = back(bare.clone(), "0.3.13-nightly.71", "0.3.13-nightly.70");
        assert_eq!(choose(NIGHTLY, "0.3.13-nightly.71", 1, &[older.clone()], &named), Choice::Stay, "an older build served instead of the named one");
        let elsewhere = {
            let mut p = bare.clone();
            p.back_to.insert(Policy::back_to_key("elsewhere/", "0.3.13-nightly.71"), "0.3.13-nightly.70".into());
            p
        };
        assert_eq!(choose(NIGHTLY, "0.3.13-nightly.71", 1, &[good.clone()], &elsewhere), Choice::Stay, "named for another platform");
        assert_eq!(choose(NIGHTLY, "0.3.13-nightly.71", 1, &[older, good.clone()], &named), Choice::Rollback(good));
    }

    /// Review CH-05: a build that reads an older data format is never taken, even with a higher version number.
    #[test]
    fn a_newer_numbered_build_of_an_older_data_format_is_not_taken() {
        let none = policy(NIGHTLY, &[]);
        let promoted = release(STABLE, "0.3.14", 1);
        assert_eq!(choose(NIGHTLY, "0.3.14-nightly.3", 2, &[promoted.clone()], &none), Choice::Stay);
        assert_eq!(choose(NIGHTLY, "0.3.14-nightly.3", 1, &[promoted.clone()], &none), Choice::Update(promoted));
    }

    /// Review 1204 #6: a build whose Social files hold Orbiters messages is never replaced by one of format 1 (0.3.13-nightly.79
    /// and before), neither by "Install Stable now" nor by a rollback, nor by a newer number of that format.
    #[test]
    fn a_build_keeping_orbiters_messages_never_goes_back_to_a_build_that_cannot_read_them() {
        const { assert!(DATA_FORMAT >= 2) };
        let before = release(NIGHTLY, "0.3.13-nightly.79", 1);
        assert!(downgrade(&before, DATA_FORMAT).is_err(), "never installed in its place");
        let none = policy(NIGHTLY, &[]);
        assert_eq!(choose(NIGHTLY, "0.3.13-nightly.80", DATA_FORMAT, &[release(STABLE, "0.3.14", 1)], &none), Choice::Stay, "not even a newer number");
        let withdrawn = back(policy(NIGHTLY, &["0.3.13-nightly.80"]), "0.3.13-nightly.80", "0.3.13-nightly.79");
        assert!(matches!(choose(NIGHTLY, "0.3.13-nightly.80", DATA_FORMAT, &[before], &withdrawn), Choice::RollbackRefused(..)), "a withdrawal does not take it back there either");
    }

    fn signed(p: &Policy) -> Fetched {
        Fetched::Signed { policy: p.clone(), bytes: serde_json::to_vec(p).unwrap() }
    }

    /// Review CH-03: an old policy served again, or a feed that cannot be read, never brings back a withdrawn build.
    #[test]
    fn the_policy_never_goes_back_and_a_failed_read_keeps_the_withdrawals() {
        let mut first = policy(STABLE, &["0.3.13-nightly.71"]);
        first.serial = 7;
        let mut restored = policy(STABLE, &[]);
        restored.serial = 8;
        // Newer: taken and remembered.
        assert_eq!(continue_policy(Some(first.clone()), signed(&restored)).unwrap().0, restored);
        assert!(continue_policy(Some(first.clone()), signed(&restored)).unwrap().1.is_some());
        // Older (a replay) or the same serial with other contents: the remembered one stays.
        assert_eq!(continue_policy(Some(restored.clone()), signed(&first)).unwrap(), (restored.clone(), None));
        let mut forged = restored.clone();
        forged.withdrawn = vec!["0.3.13".into()];
        assert_eq!(continue_policy(Some(restored.clone()), signed(&forged)).unwrap(), (restored.clone(), None));
        assert_eq!(continue_policy(Some(restored.clone()), signed(&restored)).unwrap(), (restored.clone(), None), "the same: nothing to write");
        // Unreadable or gone: the remembered one, withdrawals and default included (not the built-in nightly).
        assert_eq!(continue_policy(Some(first.clone()), Fetched::Failed(PolicyFailure::Body, "timeout".into())).unwrap().0, first);
        assert_eq!(continue_policy(Some(first.clone()), Fetched::Missing).unwrap().0, first);
        // No answer (offline, a 503): the same as unreadable; only the log differs (issues cycle 2).
        assert_eq!(continue_policy(Some(first.clone()), Fetched::Unreached("timeout".into())).unwrap(), (first.clone(), None));
        assert!(continue_policy(None, Fetched::Unreached("timeout".into())).is_err());
        // Never read one: a feed without a policy is the fallback; one that cannot be read is no answer at all.
        assert_eq!(continue_policy(None, Fetched::Missing).unwrap().0, Policy::fallback());
        assert!(continue_policy(None, Fetched::Failed(PolicyFailure::Signature, "signature".into())).is_err());
        assert_eq!(continue_policy(None, signed(&first)).unwrap().0, first);
    }

    /// Review CH-02 and CH-04: what was downloaded is checked again, with the channel and policy of the moment it is
    /// handed to the setup.
    #[test]
    fn a_downloaded_build_is_authorized_again_when_it_is_installed() {
        let none = policy(NIGHTLY, &[]);
        let nightly = release(NIGHTLY, "0.3.14-nightly.2", 1);
        fn at<'a>(channel: &'a str, chosen: bool, policy: &'a Policy) -> Install<'a> {
            Install { current: "0.3.14-nightly.1", format: 1, channel, chosen, policy }
        }
        assert!(authorize(&nightly, Purpose::Update, &at(NIGHTLY, false, &none)).is_ok());
        // Stable chosen after the download: the nightly is dropped.
        assert!(authorize(&nightly, Purpose::Update, &at(STABLE, true, &none)).is_err());
        // Following a default flipped to stable since: dropped too.
        assert!(authorize(&nightly, Purpose::Update, &at(STABLE, false, &policy(STABLE, &[]))).is_err());
        // Withdrawn after the download.
        assert!(authorize(&nightly, Purpose::Update, &at(NIGHTLY, false, &policy(NIGHTLY, &["0.3.14-nightly.2"]))).is_err());
        // An older data format.
        assert!(authorize(&release(NIGHTLY, "0.3.14-nightly.2", 0), Purpose::Update, &at(NIGHTLY, false, &none)).is_err());
        // "Install Stable now": the older stable only while Stable is the chosen channel and it is not withdrawn.
        let stable = release(STABLE, "0.3.13", 1);
        assert!(authorize(&stable, Purpose::Stable, &at(STABLE, true, &none)).is_ok());
        assert!(authorize(&stable, Purpose::Stable, &at(NIGHTLY, true, &none)).is_err(), "switched back to nightly");
        assert!(authorize(&stable, Purpose::Stable, &at(STABLE, false, &policy(STABLE, &[]))).is_err(), "never chosen");
        assert!(authorize(&stable, Purpose::Stable, &at(STABLE, true, &policy(NIGHTLY, &["0.3.13"]))).is_err(), "withdrawn");
        assert!(authorize(&stable, Purpose::Update, &at(STABLE, true, &none)).is_err(), "older, as an update");
        // A rollback only to the build named for the withdrawn version running.
        let good = release(NIGHTLY, "0.3.13-nightly.70", 1);
        fn running(policy: &Policy) -> Install<'_> {
            Install { current: "0.3.13-nightly.71", format: 1, channel: NIGHTLY, chosen: false, policy }
        }
        let named = back(policy(NIGHTLY, &["0.3.13-nightly.71"]), "0.3.13-nightly.71", "0.3.13-nightly.70");
        assert!(authorize(&good, Purpose::Rollback, &running(&named)).is_ok());
        assert!(authorize(&good, Purpose::Rollback, &running(&policy(NIGHTLY, &[]))).is_err(), "restored since");
        assert!(authorize(&good, Purpose::Rollback, &running(&policy(NIGHTLY, &["0.3.13-nightly.71"]))).is_err(), "no replacement named");
        assert!(authorize(&release(NIGHTLY, "0.3.13-nightly.71", 1), Purpose::Update, &running(&none)).is_err(), "the version running");
    }

    #[cfg(feature = "signing")]
    #[test]
    fn the_last_policy_is_remembered_per_feed_and_checked_when_read() {
        let (private, public) = crate::generate_key().unwrap();
        let dir = std::env::temp_dir().join(format!("orbiters-update-policy-store-{}", std::process::id()));
        let store = dir.join("update-policy.json");
        let mut p = policy(STABLE, &["0.3.13-nightly.71"]);
        p.serial = 3;
        let bytes = serde_json::to_vec(&SignedPolicy::sign(&p, &private).unwrap()).unwrap();
        assert!(remembered(&store, "https://a", &public).is_none());
        remember(&store, "https://a", &bytes).unwrap();
        assert_eq!(remembered(&store, "https://a", &public), Some(p.clone()));
        assert!(remembered(&store, "http://dev", &public).is_none(), "another feed's");
        let (_, other) = crate::generate_key().unwrap();
        assert!(remembered(&store, "https://a", &other).is_none(), "not signed with this key");
        let tampered = std::fs::read_to_string(&store).unwrap().replace("0.3.13-nightly.71", "0.3.13-nightly.72");
        std::fs::write(&store, tampered).unwrap();
        assert!(remembered(&store, "https://a", &public).is_none(), "changed on disk");
        let _ = std::fs::remove_dir_all(&dir);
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

    /// The website can hold installs on an older nightly than the newest published (Admin → N4N0, "Nightly offered to
    /// users"): orbiters.cc then answers `nightly.json` with that version's own kept release file, byte for byte as it was
    /// signed (`<version>/nightly.json`), and `nightly.json?newest=1` with the newest. Here are those files as the server
    /// sends them, read and chosen with the app's own code: an install on a newer nightly stays where it is (no older build,
    /// no error), an older one takes the held version, withdrawals still hold, stable is not touched.
    #[cfg(feature = "signing")]
    #[test]
    fn a_nightly_held_back_by_the_server_never_moves_an_install_backwards() {
        let (private, public) = crate::generate_key().unwrap();
        // What `cargo xtask dist` signs, and the bytes kept in `<feed>/<version>/nightly.json`.
        let kept = |version: &str| serde_json::to_vec_pretty(&crate::SignedRelease::sign(&release(NIGHTLY, version, DATA_FORMAT), &private).unwrap()).unwrap();
        let served = |bytes: Vec<u8>| crate::SignedRelease::open(&bytes, &public, NIGHTLY).unwrap();
        let (n1, n2, n3, n4) = ("0.3.14-nightly.1", "0.3.14-nightly.2", "0.3.14-nightly.3", "0.3.14-nightly.4");
        let stable = crate::SignedRelease::open(&serde_json::to_vec(&crate::SignedRelease::sign(&release(STABLE, "0.3.13", DATA_FORMAT), &private).unwrap()).unwrap(), &public, STABLE).unwrap();
        let p = policy(NIGHTLY, &[]);
        // Held on n2 while n3 and n4 are published: nightly.json is n2's kept file.
        let offered = [served(kept(n2)), stable.clone()];
        assert_eq!(choose(NIGHTLY, n1, DATA_FORMAT, &offered, &p), Choice::Update(offered[0].clone()), "an older install takes the held version");
        assert_eq!(choose(NIGHTLY, n2, DATA_FORMAT, &offered, &p), Choice::Stay);
        for newer in [n3, n4] {
            assert_eq!(choose(NIGHTLY, newer, DATA_FORMAT, &offered, &p), Choice::Stay, "{newer} stays: no older build is offered");
            let at = Install { current: newer, format: DATA_FORMAT, channel: NIGHTLY, chosen: true, policy: &p };
            assert!(authorize(&offered[0], Purpose::Update, &at).is_err(), "nor installed if it were downloaded");
        }
        // Even when the held build keeps an older data format than the install's: it stays, without a refusal to show.
        let older_format = [served(serde_json::to_vec(&crate::SignedRelease::sign(&release(NIGHTLY, n2, DATA_FORMAT - 1), &private).unwrap()).unwrap())];
        assert_eq!(choose(NIGHTLY, n4, DATA_FORMAT, &older_format, &p), Choice::Stay);
        // "Get every nightly": nightly.json?newest=1 is the newest one's file.
        assert_eq!(choose(NIGHTLY, n2, DATA_FORMAT, &[served(kept(n4)), stable.clone()], &p), Choice::Update(served(kept(n4))));
        // The held version withdrawn: nobody takes it.
        let withdrawn = policy(NIGHTLY, &[n2]);
        assert_eq!(choose(NIGHTLY, n1, DATA_FORMAT, &offered, &withdrawn), Choice::Stay);
        // Installs of a withdrawn n4 go back to the build the signed policy names once the website offers that build.
        let rollback = back(policy(NIGHTLY, &[n4]), n4, n3);
        assert_eq!(choose(NIGHTLY, n4, DATA_FORMAT, &[served(kept(n3)), stable.clone()], &rollback), Choice::Rollback(served(kept(n3))));
        assert_eq!(choose(NIGHTLY, n4, DATA_FORMAT, &offered, &rollback), Choice::Stay, "held on another build: nothing older than the policy names");
        // Stable installs never read nightly.json: the hold changes nothing for them.
        assert_eq!(feeds_of(STABLE), &[STABLE]);
        assert_eq!(choose(STABLE, "0.3.12", DATA_FORMAT, &[offered[0].clone(), stable.clone()], &p), Choice::Update(stable.clone()));
        assert_eq!(choose(STABLE, "0.3.13", DATA_FORMAT, &[served(kept(n4)), stable], &p), Choice::Stay);
    }
}
