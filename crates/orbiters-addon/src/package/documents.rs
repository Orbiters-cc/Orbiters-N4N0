//! The two signed documents of the add-on's: a package's manifest, and the policy that says which packages may run. Each is
//! `{ <name>: text, keyId, signature }`, the Ed25519 signature being of a prefix of that document's own followed by exactly the
//! text. The prefix makes a signature good for one purpose: an app release's, a manifest's and a policy's never pass for one
//! another, whatever key made them. The signature is checked before anything in the text is read.

use super::strict;
use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashSet;

pub const PRODUCT: &str = "n4n0-bridge-addon";
/// A signed file at most.
pub const DOCUMENT_BYTES: usize = 256 * 1024;
const FILE_BYTES: u64 = 90 << 20;
const PACKAGE_BYTES: u64 = 256 << 20;
const UNPACKED_BYTES: u64 = 1024 << 20;
const POLICY_DAYS: i64 = 90;
const MANIFEST_PREFIX: &str = "orbiters/n4n0-bridge-addon/manifest/v1\n";
const POLICY_PREFIX: &str = "orbiters/n4n0-bridge-addon/policy/v1\n";
/// The app's own release key, which is never the add-on's.
const APP_KEY: &str = "d3BVir4NfVL2lYsZcxzMoHr55p98WtCeGycc9UI40zo=";

pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// The public keys documents are checked with: all of them keys, none of them twice, none of them the app's own; else none.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Keys(Vec<(String, [u8; 32])>);

impl Keys {
    /// From Base64 of the 32 bytes of each.
    pub fn of(keys: &[&str]) -> Self {
        let read = |text: &&str| {
            let raw: [u8; 32] = STANDARD.decode(text).ok()?.try_into().ok()?;
            (STANDARD.encode(raw) == **text && **text != *APP_KEY).then(|| (sha256_hex(&raw)[..16].to_string(), raw))
        };
        let keys: Option<Vec<_>> = keys.iter().map(read).collect();
        let keys = keys.unwrap_or_default();
        let ids: HashSet<&String> = keys.iter().map(|(id, _)| id).collect();
        if ids.len() == keys.len() {
            Self(keys)
        } else {
            Self::default()
        }
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// A document as it was signed: what it says, and the SHA-256 of its text.
#[derive(Clone, Debug, PartialEq)]
pub struct Opened<T> {
    pub value: T,
    pub digest: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Environment {
    Dev,
    Prod,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Platform {
    #[serde(rename = "windows-x64")]
    WindowsX64,
    #[serde(rename = "macos-arm64")]
    MacosArm64,
    #[serde(rename = "macos-x64")]
    MacosX64,
}

impl Platform {
    /// This computer's; `None` where there is never a package.
    pub fn here() -> Option<Self> {
        match (std::env::consts::OS, std::env::consts::ARCH) {
            ("windows", "x86_64") => Some(Self::WindowsX64),
            ("macos", "aarch64") => Some(Self::MacosArm64),
            ("macos", "x86_64") => Some(Self::MacosX64),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::WindowsX64 => "windows-x64",
            Self::MacosArm64 => "macos-arm64",
            Self::MacosX64 => "macos-x64",
        }
    }

    pub fn mac(self) -> bool {
        self != Self::WindowsX64
    }
}

/// A member that may be left out, and is never null.
fn there<'de, T: Deserialize<'de>, D: Deserializer<'de>>(from: D) -> Result<Option<T>, D::Error> {
    T::deserialize(from).map(Some)
}

fn none<T>() -> Option<T> {
    None
}

/// Something of each platform's.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, bound(deserialize = "T: Deserialize<'de>"))]
pub struct PerPlatform<T> {
    #[serde(rename = "windows-x64", default = "none", deserialize_with = "there", skip_serializing_if = "Option::is_none")]
    pub windows_x64: Option<T>,
    #[serde(rename = "macos-arm64", default = "none", deserialize_with = "there", skip_serializing_if = "Option::is_none")]
    pub macos_arm64: Option<T>,
    #[serde(rename = "macos-x64", default = "none", deserialize_with = "there", skip_serializing_if = "Option::is_none")]
    pub macos_x64: Option<T>,
}

impl<T> PerPlatform<T> {
    pub fn of(&self, platform: Platform) -> Option<&T> {
        match platform {
            Platform::WindowsX64 => self.windows_x64.as_ref(),
            Platform::MacosArm64 => self.macos_arm64.as_ref(),
            Platform::MacosX64 => self.macos_x64.as_ref(),
        }
    }

    fn all(&self) -> impl Iterator<Item = &T> {
        self.windows_x64.iter().chain(&self.macos_arm64).chain(&self.macos_x64)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Range {
    pub min: u32,
    pub max: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Program,
    Archive,
    Notices,
}

/// A file of a package's, as it is fetched.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct File {
    pub name: String,
    pub role: Role,
    pub size: u64,
    pub sha256: String,
}

/// A file an archive unpacks to.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Unpacked {
    pub path: String,
    pub size: u64,
    pub sha256: String,
}

/// What a Mac's bundle is, as its release verified it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Mac {
    pub bundle: String,
    pub executable: String,
    pub designated_requirement: String,
    pub bundle_id: String,
    pub team_id: String,
    pub notarization_id: String,
    pub stapled: bool,
    pub verified: String,
}

/// A package's signed manifest.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Manifest {
    schema: u32,
    purpose: String,
    product: String,
    pub environment: Environment,
    pub platform: Platform,
    pub version: String,
    pub sequence: u32,
    pub released: String,
    pub commit: String,
    pub host_protocol: Range,
    pub files: Vec<File>,
    /// The program that is started.
    pub entry: String,
    #[serde(default, deserialize_with = "there", skip_serializing_if = "Option::is_none")]
    pub inventory: Option<Vec<Unpacked>>,
    #[serde(default, deserialize_with = "there", skip_serializing_if = "Option::is_none")]
    pub mac: Option<Mac>,
    #[serde(default, deserialize_with = "there", skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Release {
    pub tag: String,
    pub packages: Vec<String>,
}

/// The signed policy.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Policy {
    schema: u32,
    purpose: String,
    product: String,
    pub environment: Environment,
    pub epoch: u32,
    pub generation: u32,
    pub issued: String,
    pub expires: String,
    pub recheck_after_seconds: u64,
    pub offline_seconds: u64,
    pub disabled: bool,
    pub minimum_versions: PerPlatform<String>,
    pub allowed: PerPlatform<Vec<String>>,
    pub revoked: Vec<String>,
    pub release: Release,
}

fn hex(text: &str, n: usize) -> bool {
    text.len() == n && text.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// A relative path with forward slashes, of plain names: never absolute, a drive, a parent folder or a device's name.
pub fn safe_path(path: &str) -> bool {
    let plain = |part: &str| {
        let first = part.split('.').next().unwrap_or_default().to_ascii_lowercase();
        let device = matches!(first.as_str(), "con" | "prn" | "aux" | "nul") || (first.len() == 4 && (first.starts_with("com") || first.starts_with("lpt")) && first.ends_with(|c: char| c.is_ascii_digit()));
        let may = |c: char, start: bool| c.is_ascii_alphanumeric() || "_+@()-".contains(c) || (!start && ". ".contains(c));
        !part.is_empty() && !device && part.chars().enumerate().all(|(i, c)| may(c, i == 0)) && !part.ends_with(['.', ' '])
    };
    path.len() <= 240 && path.split('/').all(plain)
}

/// A plain semantic version, in its one spelling.
pub fn version(text: &str) -> Option<semver::Version> {
    const MOST: u64 = (1 << 53) - 1;
    let parsed = semver::Version::parse(text).ok()?;
    let numbers = [parsed.major, parsed.minor, parsed.patch].iter().all(|n| *n <= MOST);
    (text.len() <= 64 && numbers && parsed.build.is_empty() && parsed.to_string() == text).then_some(parsed)
}

/// A UTC time to the second, of a day there is, in its one spelling: Unix milliseconds.
pub fn utc(text: &str) -> Option<i64> {
    let shape = "20dd-dd-ddTdd:dd:ddZ";
    if text.len() != shape.len() || !text.bytes().zip(shape.bytes()).all(|(t, s)| if s == b'd' { t.is_ascii_digit() } else { t == s }) {
        return None;
    }
    let n = |a: usize, b: usize| text[a..b].parse::<u32>().ok();
    let month = time::Month::try_from(n(5, 7)? as u8).ok()?;
    let date = time::Date::from_calendar_date(n(0, 4)? as i32, month, n(8, 10)? as u8).ok()?;
    let at = time::Time::from_hms(n(11, 13)? as u8, n(14, 16)? as u8, n(17, 19)? as u8).ok()?;
    Some(time::PrimitiveDateTime::new(date, at).assume_utc().unix_timestamp() * 1000)
}

fn unique<'a>(list: impl IntoIterator<Item = &'a str>) -> bool {
    let mut seen = HashSet::new();
    list.into_iter().all(|name| seen.insert(name.to_ascii_lowercase()))
}

fn length(text: &str, least: usize, most: usize) -> bool {
    (least..=most).contains(&text.encode_utf16().count())
}

/// A file's name: a path of one part.
fn name(text: &str) -> bool {
    safe_path(text) && !text.contains('/')
}

impl Mac {
    fn holds(&self) -> bool {
        let id = self.bundle_id.len() <= 155 && self.bundle_id.split('.').count() >= 3 && self.bundle_id.split('.').all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'));
        let notarization: Vec<&str> = self.notarization_id.split('-').collect();
        name(&self.bundle)
            && (5..=100).contains(&self.bundle.len())
            && self.bundle.ends_with(".app")
            && name(&self.executable)
            && self.executable.len() <= 100
            && length(&self.designated_requirement, 10, 1000)
            && id
            && self.team_id.len() == 10
            && self.team_id.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
            && notarization.len() == 5
            && notarization.iter().zip([8, 4, 4, 4, 12]).all(|(p, n)| hex(p, n))
            && self.stapled
            && utc(&self.verified).is_some()
    }
}

impl Manifest {
    fn holds(&self) -> bool {
        let inventory = self.inventory.as_deref().unwrap_or_default();
        let basics = self.schema == 1
            && self.purpose == "n4n0-bridge-addon-manifest"
            && self.product == PRODUCT
            && version(&self.version).is_some()
            && (1..=i32::MAX as u32).contains(&self.sequence)
            && utc(&self.released).is_some()
            && hex(&self.commit, 40)
            && (1..=1_000_000).contains(&self.host_protocol.min)
            && (self.host_protocol.min..=1_000_000).contains(&self.host_protocol.max)
            && (1..=8).contains(&self.files.len())
            && self.files.iter().all(|f| name(&f.name) && (1..=FILE_BYTES).contains(&f.size) && hex(&f.sha256, 64))
            && safe_path(&self.entry)
            && self.inventory.as_ref().is_none_or(|i| (1..=2000).contains(&i.len()) && i.iter().all(|e| safe_path(&e.path) && hex(&e.sha256, 64)))
            && self.notes.as_ref().is_none_or(|n| length(n, 0, 4000));
        basics && self.package_holds(inventory)
    }

    fn package_holds(&self, inventory: &[Unpacked]) -> bool {
        let of = |role: Role| self.files.iter().filter(move |f| f.role == role);
        // Everything an installation holds, as one folder: the loose files and what the archives unpack to.
        let placed: Vec<String> = of(Role::Program).chain(of(Role::Notices)).map(|f| f.name.as_str()).chain(inventory.iter().map(|e| e.path.as_str())).map(str::to_ascii_lowercase).collect();
        let taken: HashSet<&str> = placed.iter().map(String::as_str).collect();
        let over_a_file = placed.iter().any(|name| name.match_indices('/').any(|(at, _)| taken.contains(&name[..at])));
        let startable = of(Role::Program).map(|f| f.name.as_str()).chain(inventory.iter().map(|e| e.path.as_str())).filter(|n| *n == self.entry).count();
        let mac = match (&self.mac, self.platform.mac()) {
            (None, false) => true,
            (Some(mac), true) => {
                mac.holds()
                    && of(Role::Archive).count() == 1
                    && of(Role::Program).count() == 0
                    && self.entry == format!("{}/Contents/MacOS/{}", mac.bundle, mac.executable)
                    && inventory.iter().all(|e| e.path.starts_with(&format!("{}/", mac.bundle)))
            }
            _ => false,
        };
        unique(self.files.iter().map(|f| f.name.as_str()))
            && unique(self.files.iter().map(|f| f.sha256.as_str()))
            && self.files.iter().map(|f| f.size).sum::<u64>() <= PACKAGE_BYTES
            && of(Role::Notices).count() >= 1
            && of(Role::Program).count() + of(Role::Archive).count() >= 1
            && (of(Role::Archive).count() > 0) == self.inventory.is_some()
            && unique(inventory.iter().map(|e| e.path.as_str()))
            && inventory.iter().map(|e| e.size).fold(0u64, u64::saturating_add) <= UNPACKED_BYTES
            && taken.len() == placed.len()
            && !over_a_file
            && startable == 1
            && mac
    }
}

impl Policy {
    fn holds(&self) -> bool {
        let digests = |list: &[String], most: usize| list.len() <= most && list.iter().all(|d| hex(d, 64)) && list.iter().collect::<HashSet<_>>().len() == list.len();
        let (Some(issued), Some(expires)) = (utc(&self.issued), utc(&self.expires)) else { return false };
        let allowed: Vec<&String> = self.allowed.all().flatten().collect();
        let revoked: HashSet<&String> = self.revoked.iter().collect();
        let tag = &self.release.tag;
        self.schema == 1
            && self.purpose == "n4n0-bridge-addon-policy"
            && self.product == PRODUCT
            && (1..=i32::MAX as u32).contains(&self.epoch)
            && (1..=i32::MAX as u32).contains(&self.generation)
            && (30..=300).contains(&self.recheck_after_seconds)
            && (60..=300).contains(&self.offline_seconds)
            && self.offline_seconds >= self.recheck_after_seconds
            && issued < expires
            && expires - issued <= POLICY_DAYS * 24 * 60 * 60 * 1000
            && self.minimum_versions.all().all(|v| version(v).is_some())
            && self.allowed.all().all(|list| digests(list, 64))
            && digests(&self.revoked, 3000)
            && (1..=100).contains(&tag.len())
            && tag.starts_with(|c: char| c.is_ascii_alphanumeric())
            && tag.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            && digests(&self.release.packages, 64)
            && allowed.iter().collect::<HashSet<_>>().len() == allowed.len()
            && !allowed.iter().any(|d| revoked.contains(d))
            && self.release.packages.iter().all(|d| allowed.contains(&d))
    }

    /// Valid at `now` (Unix milliseconds): from the moment it was issued until just before it expires.
    pub fn current(&self, now: i64) -> bool {
        utc(&self.issued).is_some_and(|t| t <= now) && !self.over(now)
    }

    pub fn over(&self, now: i64) -> bool {
        utc(&self.expires).is_none_or(|t| now >= t)
    }
}

fn open<T: DeserializeOwned>(bytes: &[u8], member: &str, prefix: &str, keys: &Keys) -> Option<(T, String)> {
    if bytes.len() > DOCUMENT_BYTES {
        return None;
    }
    let envelope = strict::parse(std::str::from_utf8(bytes).ok()?)?;
    let members = envelope.as_object()?;
    if members.len() != 3 {
        return None;
    }
    let text = members.get(member)?.as_str()?;
    let key_id = members.get("keyId")?.as_str()?;
    let signature = members.get("signature")?.as_str()?;
    let raw = STANDARD.decode(signature).ok().filter(|raw| raw.len() == 64 && STANDARD.encode(raw) == signature)?;
    let (_, key) = keys.0.iter().find(|(id, _)| id == key_id)?;
    let signed = [prefix.as_bytes(), text.as_bytes()].concat();
    ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, key).verify(&signed, &raw).ok()?;
    let value = serde_json::from_value(strict::parse(text)?).ok()?;
    Some((value, sha256_hex(text.as_bytes())))
}

/// The manifest in a signed file, once one of `keys` made its signature and it holds.
pub fn open_manifest(bytes: &[u8], keys: &Keys) -> Option<Opened<Manifest>> {
    let (value, digest) = open::<Manifest>(bytes, "addon", MANIFEST_PREFIX, keys)?;
    value.holds().then_some(Opened { value, digest })
}

/// The policy in a signed file, the same way.
pub fn open_policy(bytes: &[u8], keys: &Keys) -> Option<Opened<Policy>> {
    let (value, digest) = open::<Policy>(bytes, "policy", POLICY_PREFIX, keys)?;
    value.holds().then_some(Opened { value, digest })
}

/// Signs a document (`addon` or `policy`) with a key of a test's own.
#[cfg(any(test, feature = "fake"))]
pub fn sign(member: &str, value: &serde_json::Value, pair: &ring::signature::Ed25519KeyPair) -> Vec<u8> {
    use ring::signature::KeyPair as _;
    let prefix = if member == "addon" { MANIFEST_PREFIX } else { POLICY_PREFIX };
    let text = value.to_string();
    let signature = pair.sign(&[prefix.as_bytes(), text.as_bytes()].concat());
    let id = &sha256_hex(pair.public_key().as_ref())[..16];
    serde_json::json!({ member: text, "keyId": id, "signature": STANDARD.encode(signature) }).to_string().into_bytes()
}
