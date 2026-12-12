//! `cargo xtask publish`: makes `target/dist/<version>/` a channel's release on orbiters.cc. The files go over SSH to
//! the folder the site serves as `/downloads/desktop` (Caddy, server repository): the setup under its version, then
//! (stable only) as `OrbitersSetup.exe`, the download link people are given, and last the release file, which is what
//! installed apps read. Each lands under a temporary name and is renamed once whole, so nobody downloads half a file,
//! and no app hears of a version whose setup is not there yet.

use crate::{output, run, Config};
use anyhow::Context as _;
use orbiters_update::{Release, SignedRelease};
use std::path::Path;
use std::process::Command;

/// A stable version goes out on stable only, a nightly one (`-nightly.N`, or the `-dev.N` of before) on nightly only: an
/// install of stable never takes a nightly, and nightly installs read stable too (`orbiters_update::channels`).
pub fn fits(version: &str, channel: &str) -> anyhow::Result<()> {
    use orbiters_update::channels::{is_nightly_version, is_stable_version, NIGHTLY};
    match channel {
        c if c == orbiters_update::STABLE => anyhow::ensure!(is_stable_version(version), "{version} is not a stable version: the stable channel takes X.Y.Z only"),
        c if c == NIGHTLY => anyhow::ensure!(is_nightly_version(version), "{version} is not a nightly version (X.Y.Z-nightly.N): cargo xtask bump --nightly"),
        _ => anyhow::bail!("{channel} is no channel: nightly or stable"),
    }
    Ok(())
}

/// Refuses a version that is not after the channel's current release. Only "there is none yet" lets a version out without one
/// to compare with: a site that cannot be asked, or a release that cannot be read, stops here.
pub fn ensure_newer(version: &str, channel: &str) -> anyhow::Result<()> {
    newer(version, channel, served(channel)?.as_ref(), None)
}

/// The same for the development environment's feed on this computer.
pub fn ensure_newer_dev(config: &Config, version: &str, channel: &str) -> anyhow::Result<()> {
    match config.dev_feed()? {
        Some(feed) => newer(version, channel, in_folder(&feed.join(orbiters_update::PLATFORM_FOLDER), channel)?.as_ref(), None),
        None => Ok(()),
    }
}

/// `current`, the release out now, against `version`: older, or the very `same` release put out again (an upload that was cut).
fn newer(version: &str, channel: &str, current: Option<&Release>, same: Option<&Release>) -> anyhow::Result<()> {
    fits(version, channel)?;
    let Some(current) = current else {
        println!("No {channel} release is out yet.");
        return Ok(());
    };
    let again = same.is_some_and(|mine| mine.version == current.version && mine.installer.sha256 == current.installer.sha256);
    anyhow::ensure!(
        again || orbiters_update::is_newer(version, &current.version),
        "the {channel} channel already has {} (cargo xtask bump <version>, or --force to publish {version} anyway)",
        current.version
    );
    Ok(())
}

fn key() -> anyhow::Result<[u8; 32]> {
    orbiters_update::public_key().context("crates/orbiters-update/update-key.pub holds no key (cargo xtask keygen)")
}

/// The channel's current release on production, as an app sees it; `None` only where the feed says it has none.
pub fn served_release(channel: &str) -> anyhow::Result<Option<Release>> {
    served(channel)
}

/// The channel's current release, as an app sees it; `None` only where the feed says it has none.
fn served(channel: &str) -> anyhow::Result<Option<Release>> {
    none_yet(orbiters_update::net::fetch_release(channel, &key()?))
}

fn none_yet(fetched: anyhow::Result<Release>) -> anyhow::Result<Option<Release>> {
    match fetched {
        Ok(current) => Ok(Some(current)),
        Err(e) if orbiters_update::net::none_published(&e) => Ok(None),
        Err(e) => Err(e.context("what is released now could not be read, so nothing newer can be said to be")),
    }
}

/// The release file of `channel` in a feed's `folder`; `None` when it has none.
fn in_folder(folder: &Path, channel: &str) -> anyhow::Result<Option<Release>> {
    let file = folder.join(format!("{channel}.json"));
    match std::fs::read(&file) {
        Ok(bytes) => SignedRelease::open(&bytes, &key()?, channel).map(Some).with_context(|| format!("{} cannot be read as a release", file.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| file.display().to_string()),
    }
}

/// Whether what was put out is what is served: said once all the rest is done, and then a failure of the command.
#[must_use]
pub struct Published(Result<(), String>);

impl Published {
    fn seen(version: &str, channel: &str, seen: anyhow::Result<Release>) -> Self {
        let url = orbiters_update::offer_url(&orbiters_update::feed(), channel, orbiters_update::every_nightly());
        Self(match seen {
            Ok(seen) if seen.version == version => {
                println!("\n{url} now serves {version} on {channel}.");
                offered_now(version, channel);
                Ok(())
            }
            Ok(seen) => Err(format!("{version} was put out, but {url} still serves {} on {channel} (a cache, or the folder is not the one served)", seen.version)),
            Err(e) => Err(format!("{version} was put out, but {url} did not serve it back: {e:#}")),
        })
    }

    pub fn served(self) -> anyhow::Result<()> {
        self.0.map_err(anyhow::Error::msg)
    }
}

/// Says which nightly installs are offered when the website holds them on another one than `version`, the newest (Admin →
/// N4N0, "Nightly offered to users"): the release is out and listed there, and offered once chosen or set back to automatic.
fn offered_now(version: &str, channel: &str) {
    if channel != orbiters_update::channels::NIGHTLY {
        return;
    }
    match key().and_then(|key| orbiters_update::net::fetch_offered_release(channel, &key)) {
        Ok(offered) if offered.version != version => println!(
            "Installs on nightly are held on {} (the website's Admin → N4N0, Nightly offered to users): {version} is listed there and offered once chosen, or with every new nightly again.",
            offered.version
        ),
        Ok(_) => {}
        Err(e) => println!("What installs on nightly are offered could not be read: {e:#}"),
    }
}

/// The release file `target/dist/<version>/` holds, as the apps will check it: of this version, for this very setup, and made
/// of a commit.
fn made(dist: &Path, files: &Files, version: &str, channel: &str) -> anyhow::Result<Release> {
    // Whatever else is forced: a stable channel never names a nightly (an old 0.3.12 install would take it), nor the
    // reverse (review CH-07).
    fits(version, channel)?;
    let release_file = dist.join(format!("{channel}.json"));
    let bytes = std::fs::read(&release_file).with_context(|| format!("no {} (cargo xtask dist)", release_file.display()))?;
    let release = SignedRelease::open(&bytes, &key()?, channel)?;
    anyhow::ensure!(release.version == version, "{} is of version {}, not {version}", release_file.display(), release.version);
    anyhow::ensure!(
        crate::commit::is_commit(&release.commit),
        "{} was built from {:?}, which is no commit: commit the changes and build it again (cargo xtask release)",
        release_file.display(),
        release.commit
    );
    let setup = &files.installer;
    anyhow::ensure!(
        std::fs::metadata(setup).map(|m| m.len()).ok() == Some(release.installer.size) && orbiters_update::sha256_file(setup)? == release.installer.sha256,
        "{} is not the setup the release file names (cargo xtask dist again)",
        setup.display()
    );
    Ok(release)
}

/// The release `target/dist/<version>/` holds for `channel`, checked as [`publish`] checks it before putting it out: signed
/// with the release key, of this version, made of a commit, and naming the very setup beside it.
pub fn built(version: &str, channel: &str) -> anyhow::Result<Release> {
    made(&crate::target_dir().join("dist").join(version), &release_files(version), version, channel)
}

/// What a release gives installed apps and people: the file its release names, in the channel's feed; the one people
/// download, and the name that always means the latest (Windows' setup is both).
struct Files {
    installer: std::path::PathBuf,
    /// Published under `<version>/`, beside the installer.
    download: Option<std::path::PathBuf>,
    /// The stable channel's name for the latest, in the feed's folder.
    latest: String,
}

fn release_files(version: &str) -> Files {
    let dist = crate::target_dir().join("dist").join(version);
    if cfg!(target_os = "macos") {
        Files {
            installer: dist.join(orbiters_update::mac_archive_name(version)),
            download: Some(dist.join(orbiters_update::mac_disk_image_name(version))),
            latest: "Orbiters-N4N0-macos-arm64.dmg".into(),
        }
    } else {
        Files { installer: dist.join(format!("OrbitersSetup-{version}.exe")), download: None, latest: "OrbitersSetup.exe".into() }
    }
}

pub fn publish(config: &Config, version: &str, channel: &str, force: bool) -> anyhow::Result<Published> {
    let dist = crate::target_dir().join("dist").join(version);
    let files = release_files(version);
    let setup = files.installer.clone();
    let release_file = dist.join(format!("{channel}.json"));
    // What the apps will check, checked first.
    let release = made(&dist, &files, version, channel)?;
    if !force {
        newer(version, channel, served(channel)?.as_ref(), Some(&release))?;
    }
    let host = config.host();
    let remote = format!("{}/{}", config.remote_dir(), orbiters_update::PLATFORM_FOLDER).trim_end_matches('/').to_string();
    let file_name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let versioned = format!("{remote}/{version}/{}", file_name(&setup));
    println!("\n== Uploading to {host}:{remote}");
    ssh(&host, &format!("mkdir -p {}", quote(&format!("{remote}/{version}"))))?;
    upload(&host, &setup, &versioned, Some(&release.installer.sha256))?;
    let mut download = versioned.clone();
    if let Some(image) = &files.download {
        download = format!("{remote}/{version}/{}", file_name(image));
        upload(&host, image, &download, None)?;
    }
    // Upload the signed release file once, then atomically place it both beside the version's setup (for `--back-to`)
    // and as the channel's live release (plus `OrbitersSetup.exe` for stable) in a single SSH round-trip.
    let archived = format!("{remote}/{version}/{channel}.json");
    let archived_part = format!("{archived}.part");
    let live = format!("{remote}/{channel}.json");
    let live_part = format!("{live}.part");
    run(Command::new("scp").args(["-q", "-o", "BatchMode=yes"]).arg(&release_file).arg(format!("{host}:{archived_part}")))?;
    let mut finalize = String::new();
    if channel == orbiters_update::STABLE {
        let latest = format!("{remote}/{}", files.latest);
        let latest_part = format!("{latest}.part");
        finalize.push_str(&format!("cp -f {} {} && mv -f {} {} && ", quote(&download), quote(&latest_part), quote(&latest_part), quote(&latest)));
    }
    finalize.push_str(&format!(
        "chmod 644 {ap} && cp -f {ap} {lp} && mv -f {ap} {a} && mv -f {lp} {l}",
        ap = quote(&archived_part),
        lp = quote(&live_part),
        a = quote(&archived),
        l = quote(&live),
    ));
    ssh(&host, &finalize)?;

    // As an app sees it.
    Ok(Published::seen(version, channel, orbiters_update::net::fetch_release(channel, &key()?)))
}

/// `cargo xtask publish --dev`: makes `target/dist/<version>/` the channel's release in the development environment,
/// the folder the development server on this computer serves at [`orbiters_update::DEVELOPMENT_FEED`] (the server
/// repository's `docker-data/downloads/desktop`). The same files, in the same order, as [`publish`]; copied, not
/// uploaded. The feed keeps the last [`KEPT`] versions; GitHub keeps them all.
pub fn publish_dev(config: &Config, version: &str, channel: &str, force: bool) -> anyhow::Result<Published> {
    orbiters_update::set_development(true);
    let dist = crate::target_dir().join("dist").join(version);
    let files = release_files(version);
    let release_file = dist.join(format!("{channel}.json"));
    // A Mac without the release key makes no release file, and one without the server has no feed: GitHub only.
    let Some(dir) = config.dev_feed()?.filter(|_| !cfg!(target_os = "macos") || release_file.exists()) else {
        println!("\nNothing for the development environment's feed: this computer has no release key, or no server.");
        return Ok(Published(Ok(())));
    };
    let release = made(&dist, &files, version, channel)?;
    if !force {
        newer(version, channel, in_folder(&dir.join(orbiters_update::PLATFORM_FOLDER), channel)?.as_ref(), Some(&release))?;
    }
    println!("\n== Copying to the development environment: {}", dir.display());
    let feed = dir.clone();
    let dir = place_in(&dir, version, channel, &files, &release_file)?;
    if channel == orbiters_update::channels::NIGHTLY {
        if let Some(note) = carry_old_installs(&feed, &crate::private_key(config)?)? {
            println!("{note}");
        }
    }
    for old in prune(&dir, KEPT) {
        println!("Took {old} out of the feed (GitHub keeps it).");
    }
    Ok(Published::seen(version, channel, orbiters_update::net::fetch_release(channel, &key()?)))
}

/// `cargo xtask publish --to <folder>`: the feed files of `target/dist/<version>/` written in `folder` as the server's
/// downloads folder holds them (the setup under `<version>/`, the signed `<channel>.json`), with the same checks as
/// [`publish`] against what the folder holds, then read back from there with the release key. A dry run's feed:
/// nothing is uploaded.
pub fn publish_to(folder: &Path, version: &str, channel: &str, force: bool) -> anyhow::Result<()> {
    let dist = crate::target_dir().join("dist").join(version);
    let files = release_files(version);
    let release_file = dist.join(format!("{channel}.json"));
    let release = made(&dist, &files, version, channel)?;
    if !force {
        newer(version, channel, in_folder(&folder.join(orbiters_update::PLATFORM_FOLDER), channel)?.as_ref(), Some(&release))?;
    }
    println!("\n== Writing the feed files in {}", folder.display());
    let dir = place_in(folder, version, channel, &files, &release_file)?;
    let back = in_folder(&dir, channel)?.with_context(|| format!("no {channel}.json in {} after writing it", dir.display()))?;
    anyhow::ensure!(back.version == version && back.installer == release.installer, "{} does not name {version}'s setup", dir.join(format!("{channel}.json")).display());
    let setup = dir.join(&back.installer.url);
    anyhow::ensure!(orbiters_update::sha256_file(&setup)? == back.installer.sha256, "{} is not the setup the release names", setup.display());
    println!("{} names {version} (signed with the release key), and its setup is there: {}", dir.join(format!("{channel}.json")).display(), setup.display());
    if channel == orbiters_update::channels::NIGHTLY {
        if let Some(note) = carry_old_installs(folder, &crate::private_key(&Config::load()?)?)? {
            println!("{note}");
        }
    }
    Ok(())
}

/// Builds from before channels (every one up to 0.3.13-dev.68) read `stable.json` alone, and take only a release signed for
/// the stable channel that is newer than theirs. Where a feed's `stable.json` names no stable version yet (the
/// development feed, which named 0.3.13-dev.68), the newest nightly of `feed` (this platform's folder of it) is written
/// there too, signed for stable, so those installs move to it by themselves: nobody reinstalls by hand. Nothing is
/// written once a stable version is there (the 0.3.13 bridge), so production's `stable.json` (0.3.12, then the bridge) is
/// never touched. Builds with channels never take it: `channels::choose` leaves a stable-channel release of a nightly
/// version out, and `channels::authorize` refuses it. What was written, in words; `None`: nothing to write.
pub fn carry_old_installs(feed: &Path, private_key: &[u8]) -> anyhow::Result<Option<String>> {
    carry_with(feed, orbiters_update::PLATFORM_FOLDER, private_key, &key()?)
}

/// `feed` is the feed's root: a release's setup is named from there (`macos/<version>/…` on a Mac, Astra's VERIFY-CHANNELS2
/// step 6), its release files are in `platform`'s folder of it.
fn carry_with(feed: &Path, platform: &str, private_key: &[u8], public: &[u8; 32]) -> anyhow::Result<Option<String>> {
    use orbiters_update::channels::{is_stable_version, NIGHTLY};
    let dir = &feed.join(platform);
    let in_folder = |dir: &Path, channel: &str| -> anyhow::Result<Option<Release>> {
        let file = dir.join(format!("{channel}.json"));
        match std::fs::read(&file) {
            Ok(bytes) => SignedRelease::open(&bytes, public, channel).map(Some).with_context(|| format!("{} cannot be read as a release", file.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e).with_context(|| file.display().to_string()),
        }
    };
    let (Some(nightly), Some(stable)) = (in_folder(dir, NIGHTLY)?, in_folder(dir, orbiters_update::STABLE)?) else { return Ok(None) };
    if is_stable_version(&stable.version) || !orbiters_update::is_newer(&nightly.version, &stable.version) {
        return Ok(None);
    }
    let setup = feed.join(&nightly.installer.url);
    anyhow::ensure!(orbiters_update::sha256_file(&setup).ok().as_deref() == Some(nightly.installer.sha256.as_str()), "{} is not the setup nightly.json names", setup.display());
    let release = Release { channel: orbiters_update::STABLE.into(), ..nightly.clone() };
    let signed = SignedRelease::sign(&release, private_key)?;
    let file = dir.join(format!("{}.json", orbiters_update::STABLE));
    let part = dir.join(format!("{}.json.part", orbiters_update::STABLE));
    std::fs::write(&part, serde_json::to_vec_pretty(&signed)?).with_context(|| part.display().to_string())?;
    std::fs::rename(&part, &file).with_context(|| file.display().to_string())?;
    let back = in_folder(dir, orbiters_update::STABLE)?.with_context(|| format!("no {} after writing it", file.display()))?;
    anyhow::ensure!(back.version == nightly.version && back.installer == nightly.installer, "{} does not name {}'s setup", file.display(), nightly.version);
    Ok(Some(format!(
        "{} now names {} too (signed for stable, in place of {}): the installs from before channels there take it by themselves.",
        file.display(),
        nightly.version,
        stable.version
    )))
}

/// Copies a release's files into a feed folder's platform folder, in the order [`publish`] uploads them: the setup (and
/// a Mac's disk image), the stable channel's latest name, the archived release file beside the setup, then the release
/// file. Returns the platform folder.
fn place_in(feed: &Path, version: &str, channel: &str, files: &Files, release_file: &Path) -> anyhow::Result<std::path::PathBuf> {
    let place = |from: &Path, to: &Path| -> anyhow::Result<()> {
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let part = to.with_file_name(format!("{}.part", to.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()));
        std::fs::copy(from, &part).with_context(|| format!("{} cannot be written", part.display()))?;
        std::fs::rename(&part, to).with_context(|| format!("{} cannot be replaced", to.display()))?;
        Ok(())
    };
    let setup = &files.installer;
    let dir = feed.join(orbiters_update::PLATFORM_FOLDER);
    let versioned = dir.join(version).join(setup.file_name().expect("a file"));
    place(setup, &versioned)?;
    if let Some(image) = &files.download {
        place(image, &dir.join(version).join(image.file_name().expect("a file")))?;
    }
    if channel == orbiters_update::STABLE {
        place(files.download.as_ref().unwrap_or(setup), &dir.join(&files.latest))?;
    }
    place(release_file, &dir.join(version).join(format!("{channel}.json")))?;
    place(release_file, &dir.join(format!("{channel}.json")))?;
    Ok(dir)
}

/// How many versions the development feed keeps.
const KEPT: usize = 8;

/// Takes out of a feed's `folder` the versions before the newest `keep`, and never one a channel's release file there names:
/// the files a release put in a version's folder, and the folder once empty. What else is there stays. Those taken out, named;
/// one that could not be (a download of it under way) is left for the next time.
fn prune(folder: &Path, keep: usize) -> Vec<String> {
    let entries = |dir: &Path| std::fs::read_dir(dir).map(|d| d.flatten().map(|e| e.path()).collect::<Vec<_>>()).unwrap_or_default();
    let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    // What the release files there name. One that cannot be read may name any: nothing is taken out.
    let mut named = Vec::new();
    for file in entries(folder).into_iter().filter(|p| p.extension().is_some_and(|x| x == "json")) {
        let Some(channel) = file.file_stem().map(|s| s.to_string_lossy().into_owned()) else { continue };
        if !orbiters_update::channels::is_channel(&channel) {
            continue;
        }
        match in_folder(folder, &channel) {
            Ok(Some(release)) => named.push(release.version),
            Ok(None) => {}
            Err(e) => {
                println!("Nothing was taken out of the feed: {e:#}");
                return Vec::new();
            }
        }
    }
    prune_versions(folder, keep, &named).into_iter().map(|p| name(&p)).collect()
}

fn prune_versions(folder: &Path, keep: usize, named: &[String]) -> Vec<std::path::PathBuf> {
    let entries = |dir: &Path| std::fs::read_dir(dir).map(|d| d.flatten().map(|e| e.path()).collect::<Vec<_>>()).unwrap_or_default();
    let mut versions: Vec<(semver::Version, std::path::PathBuf)> = entries(folder)
        .into_iter()
        .filter(|p| std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir()))
        .filter_map(|p| Some((semver::Version::parse(p.file_name()?.to_str()?).ok()?, p)))
        .collect();
    versions.sort_by(|a, b| b.0.cmp(&a.0));
    let mut gone = Vec::new();
    for (version, dir) in versions.into_iter().skip(keep) {
        let version = version.to_string();
        if named.contains(&version) {
            continue;
        }
        for file in [format!("OrbitersSetup-{version}.exe"), orbiters_update::mac_archive_name(&version), orbiters_update::mac_disk_image_name(&version)] {
            let _ = std::fs::remove_file(dir.join(&file));
            let _ = std::fs::remove_file(dir.join(format!("{file}.part")));
        }
        if std::fs::remove_dir(&dir).is_ok() {
            gone.push(dir);
        }
    }
    gone
}

/// Whether production's server already has everything a desktop commit on main may call: the server checkout on the box
/// (the folder above the feed's `docker-data/downloads/desktop`) must contain its repository's `main`. The server pins no
/// contracts to compare (it implements their documents by hand); the landing order is contracts, then server, then
/// desktop, so a desktop commit on main needs at most what the server's main has. A server main ahead of production
/// means: deploy the server first. Asked over the same ssh as `publish` (the LAN alias, not GitHub Actions).
pub fn server_runs_main(config: &crate::Config) -> anyhow::Result<String> {
    let remote = config.remote_dir();
    let server = remote
        .strip_suffix("/docker-data/downloads/desktop")
        .with_context(|| format!("{remote} is not a server checkout's docker-data/downloads/desktop: the server's commit cannot be found"))?;
    let host = config.host();
    let ask = |command: &str| output(Command::new("ssh").args(["-o", "BatchMode=yes", &host, command]));
    // Fetch remote URL and deployed HEAD in a single SSH round-trip.
    let info = ask(&format!(
        "(git -C {0} remote get-url github 2>/dev/null || git -C {0} remote get-url origin) && git -C {0} rev-parse HEAD",
        quote(server)
    ))?;
    let mut info_lines = info.lines().map(str::trim).filter(|l| !l.is_empty());
    let url = info_lines.next().context("production's server checkout has no git remote")?.to_string();
    let runs = info_lines.next().context("production's server checkout has no HEAD")?.to_string();
    let main = output(Command::new("git").args(["ls-remote", &url, "refs/heads/main"]))?;
    let main = main.split_whitespace().next().with_context(|| format!("{url} has no main"))?.to_string();
    let has = ask(&format!("git -C {0} cat-file -e {1}^{{commit}} 2>/dev/null && git -C {0} merge-base --is-ancestor {1} HEAD && echo yes || echo no", quote(server), main))?;
    anyhow::ensure!(
        has.trim() == "yes",
        "production's server runs {}, which does not have the server's main ({}): deploy the server first (contracts, then server, then this release)",
        &runs[..runs.len().min(8)],
        &main[..main.len().min(8)]
    );
    Ok(format!("Production's server runs {}, which has the server's main ({}).", &runs[..runs.len().min(8)], &main[..main.len().min(8)]))
}

/// Where releases also go: this repository on GitHub, a release per `desktop-v<version>` tag with its setup attached.
pub const GITHUB_REPO: &str = "Orbiters-cc/Orbiters-N4N0";

/// The GitHub release of `version`: its tag (pushed already) with `target/dist/<version>/`'s setup attached, through
/// GitHub's CLI (`gh`, signed in). For a version released there already, its setup is replaced.
pub fn github(version: &str, notes: &str, unsigned: bool) -> anyhow::Result<()> {
    let tag = format!("desktop-v{version}");
    let assets: Vec<std::path::PathBuf> =
        if cfg!(target_os = "macos") { crate::macos::release_assets(version) } else { vec![crate::target_dir().join("dist").join(version).join(format!("OrbitersSetup-{version}.exe"))] };
    for asset in &assets {
        anyhow::ensure!(asset.is_file(), "no {} (cargo xtask dist)", asset.display());
    }
    let setup = assets[0].clone();
    // The tag is on the commit that setup was made of (a Mac without the release key has no release file that says so).
    let channel = if orbiters_update::channels::is_nightly_version(version) { orbiters_update::channels::NIGHTLY } else { orbiters_update::STABLE };
    let folder = crate::target_dir().join("dist").join(version);
    let release = match in_folder(&folder, channel)? {
        Some(release) => Some(release),
        None => in_folder(&folder, orbiters_update::STABLE)?,
    };
    if let Some(release) = release {
        let tagged = output(Command::new("git").current_dir(crate::root()).args(["ls-remote", "origin", &format!("refs/tags/{tag}"), &format!("refs/tags/{tag}^{{}}")]))?;
        let tagged = tagged.lines().filter_map(|l| l.split_whitespace().next()).next_back();
        anyhow::ensure!(tagged == Some(release.commit.as_str()), "{tag} at origin is on {tagged:?}, and the setup was made of {:?}", release.commit);
    }
    let mut body = if notes.trim().is_empty() { format!("Orbiters - N4N0 {version}.") } else { notes.trim().to_string() };
    if cfg!(target_os = "macos") {
        body.push_str(&format!(
            "\n\nInstall on a Mac with Apple silicon: open `{}` below and drag the app to Applications. It is not notarized yet: the first time, macOS refuses to open it; then allow it in System Settings, Privacy & Security, Open Anyway.",
            orbiters_update::mac_disk_image_name(version)
        ));
    } else {
        body.push_str(&format!("\n\nInstall: download `OrbitersSetup-{version}.exe` below and run it (for you only, no administrator rights)."));
        if unsigned {
            body.push_str(" It is not code-signed yet: Windows SmartScreen warns about it (More info, then Run anyway).");
        }
    }
    let body = without_mentions(&body);
    let notes_file = setup.with_file_name("github-notes.md");
    std::fs::write(&notes_file, &body)?;
    let exists = Command::new("gh").args(["release", "view", &tag, "--repo", GITHUB_REPO]).output().is_ok_and(|o| o.status.success());
    if exists {
        run(Command::new("gh").args(["release", "upload", &tag, "--repo", GITHUB_REPO, "--clobber"]).args(&assets))?;
    } else {
        run(Command::new("gh")
            .args(["release", "create", &tag, "--repo", GITHUB_REPO, "--verify-tag", "--title", &format!("Orbiters - N4N0 {version}")])
            .args(orbiters_update::channels::is_nightly_version(version).then_some("--prerelease"))
            .arg("--notes-file")
            .arg(&notes_file)
            .args(&assets))?;
    }
    let _ = std::fs::remove_file(&notes_file);
    println!("\nhttps://github.com/{GITHUB_REPO}/releases/tag/{tag}");
    Ok(())
}

/// Copies `local` to `remote` through `<remote>.part`, checked against `sha256` there when given, then renamed in one SSH call.
pub(crate) fn upload(host: &str, local: &Path, remote: &str, sha256: Option<&str>) -> anyhow::Result<()> {
    let part = format!("{remote}.part");
    run(Command::new("scp").args(["-q", "-o", "BatchMode=yes"]).arg(local).arg(format!("{host}:{part}")))?;
    if let Some(expected) = sha256 {
        let cmd = format!(
            "got=$(sha256sum {p} | awk '{{print $1}}'); if [ \"$got\" != {e} ]; then echo \"$got\"; exit 42; fi; chmod 644 {p} && mv -f {p} {r}",
            p = quote(&part),
            e = quote(expected),
            r = quote(remote),
        );
        let out = Command::new("ssh").args(["-o", "BatchMode=yes", host, &cmd]).output().context("ssh could not start")?;
        if out.status.code() == Some(42) {
            anyhow::bail!("{part} arrived damaged ({})", String::from_utf8_lossy(&out.stdout).trim());
        }
        anyhow::ensure!(out.status.success(), "ssh finalize {remote} failed: {}", String::from_utf8_lossy(&out.stderr).trim());
        Ok(())
    } else {
        ssh(host, &format!("chmod 644 {} && mv -f {} {}", quote(&part), quote(&part), quote(remote)))
    }
}

fn ssh(host: &str, command: &str) -> anyhow::Result<()> {
    run(Command::new("ssh").args(["-o", "BatchMode=yes", host, command]))
}

/// A word for the remote shell, in single quotes.
fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// GitHub turns every bare `@word` of a release's text into a link to the account of that name and lists that
/// account on the release (2026-12-08: "@names" in nightly.14's notes put the stranger "NAMEs" on it). Release notes
/// never mean to notify anyone, so each bare `@word` is written as code, which GitHub leaves alone. Text already in
/// code, and an address (a letter or digit before the `@`), stay as they are.
fn without_mentions(text: &str) -> String {
    let name = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '/';
    let mut out = String::with_capacity(text.len() + 8);
    let mut in_code = false;
    let mut before: Option<char> = None;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '`' {
            in_code = !in_code;
        }
        let starts_name = chars.peek().is_some_and(|n| n.is_ascii_alphanumeric());
        if c == '@' && !in_code && starts_name && !before.is_some_and(|b| b.is_alphanumeric()) {
            out.push_str("`@");
            while let Some(n) = chars.peek().copied().filter(|n| name(*n)) {
                out.push(n);
                chars.next();
            }
            out.push('`');
            before = Some('`');
            continue;
        }
        out.push(c);
        before = Some(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The owner, 2026-12-08: a stranger's account stood on nightly.14's release because its notes said "@names".
    #[test]
    fn release_notes_never_mention_an_account() {
        assert_eq!(without_mentions("invites and @names are left alone."), "invites and `@names` are left alone.");
        assert_eq!(without_mentions("@first, (@second) and @org/team"), "`@first`, (`@second`) and `@org/team`");
        assert_eq!(without_mentions("already `@quoted` and ``` @fenced ```"), "already `@quoted` and ``` @fenced ```");
        assert_eq!(without_mentions("write to someone@example.org at 5 @ 3"), "write to someone@example.org at 5 @ 3");
        assert!(!without_mentions("a\n@b").replace("`@b`", "").contains('@'));
    }

    /// The owner, 2026-12-03: nobody who has any build installed does anything by hand. Builds up to 0.3.13-dev.68 read
    /// stable.json alone; where it names no stable version (the development feed), each newer nightly is carried there,
    /// signed for stable, as those builds read it; never once a stable version is there (production's 0.3.12, the bridge).
    #[test]
    fn the_installs_from_before_channels_are_carried_until_a_stable_version_is_there() {
        let (private, public) = orbiters_update::generate_key().unwrap();
        for platform in ["", "macos/"] {
            let feed = std::env::temp_dir().join(format!("xtask-carry-{}-{}", platform.len(), std::process::id()));
            let _ = std::fs::remove_dir_all(&feed);
            let dir = feed.join(platform);
            std::fs::create_dir_all(&dir).unwrap();
            let put = |channel: &str, version: &str| {
                let setup = format!("{platform}{version}/OrbitersSetup-{version}.exe");
                std::fs::create_dir_all(dir.join(version)).unwrap();
                std::fs::write(feed.join(&setup), version).unwrap();
                let installer = orbiters_update::Artifact { url: setup.clone(), sha256: orbiters_update::sha256_file(&feed.join(&setup)).unwrap(), size: version.len() as u64 };
                let r = Release { channel: channel.into(), installer, ..release(version, "") };
                std::fs::write(dir.join(format!("{channel}.json")), serde_json::to_vec_pretty(&SignedRelease::sign(&r, &private).unwrap()).unwrap()).unwrap();
            };
            // As a build from before channels reads it: signed for stable, or nothing.
            let stable_of = || SignedRelease::open(&std::fs::read(dir.join("stable.json")).unwrap(), &public, orbiters_update::STABLE).unwrap();
            put("stable", "0.3.13-dev.68");
            put("nightly", "0.3.13-nightly.71");
            assert!(carry_with(&feed, platform, &private, &public).unwrap().is_some());
            let carried = stable_of();
            assert_eq!(carried.version, "0.3.13-nightly.71");
            assert!(orbiters_update::is_newer(&carried.version, "0.3.13-dev.68"), "dev.68 takes it");
            assert_eq!(orbiters_update::sha256_file(&feed.join(&carried.installer.url)).unwrap(), carried.installer.sha256);
            assert!(carry_with(&feed, platform, &private, &public).unwrap().is_none(), "already there");
            put("nightly", "0.3.13-nightly.72");
            assert!(carry_with(&feed, platform, &private, &public).unwrap().is_some());
            assert_eq!(stable_of().version, "0.3.13-nightly.72", "each newer nightly, until the bridge");
            put("stable", "0.3.13");
            put("nightly", "0.3.14-nightly.1");
            assert!(carry_with(&feed, platform, &private, &public).unwrap().is_none());
            assert_eq!(stable_of().version, "0.3.13", "a stable version is never replaced");
            let _ = std::fs::remove_dir_all(&feed);
        }
    }

    fn release(version: &str, sha256: &str) -> Release {
        Release {
            data_format: 0,
            product: orbiters_update::PRODUCT.into(),
            channel: orbiters_update::STABLE.into(),
            version: version.into(),
            released: String::new(),
            commit: String::new(),
            notes: String::new(),
            installer: orbiters_update::Artifact { url: String::new(), sha256: sha256.into(), size: 1 },
        }
    }

    /// PRJ-51: "there is none yet" is the one answer that lets a version out with nothing to compare; a site that cannot be
    /// asked or a release that cannot be read never does. The very release that is out may be put out again.
    #[test]
    fn a_version_is_compared_or_it_is_not_released() {
        let none = || Err(anyhow::Error::from(orbiters_update::net::no_release()).context("stable.json"));
        assert!(none_yet(none()).unwrap().is_none());
        for failed in ["connection refused", "the signature does not match", "500"] {
            assert!(none_yet(Err(anyhow::anyhow!(failed))).is_err(), "{failed}");
        }
        let (out, mine) = (release("0.3.10-dev.6", "a"), release("0.3.10-dev.6", "a"));
        newer("0.3.10-dev.7", "nightly", Some(&out), None).unwrap();
        newer("0.3.10-dev.5", "nightly", None, None).unwrap();
        for version in ["0.3.10-dev.5", "0.3.10-dev.6", "0.3.9-nightly.1"] {
            assert!(newer(version, "nightly", Some(&out), None).is_err(), "{version}");
        }
        newer("0.3.10-dev.6", "nightly", Some(&out), Some(&mine)).unwrap();
        assert!(newer("0.3.10-dev.6", "nightly", Some(&out), Some(&release("0.3.10-dev.6", "b"))).is_err(), "another build of the version that is out");
        // Each channel takes its own kind of version only: a stable install never takes a nightly.
        assert!(newer("0.3.10-nightly.7", "stable", None, None).is_err(), "a nightly on stable");
        assert!(newer("0.3.10", "nightly", None, None).is_err(), "a stable version on nightly");
        assert!(newer("0.3.10-beta.1", "stable", None, None).is_err() && newer("0.3.10-beta.1", "nightly", None, None).is_err());
        assert!(newer("0.3.10", "beta", None, None).is_err(), "no such channel");
        newer("0.3.10", "stable", None, None).unwrap();
        newer("0.3.10-nightly.7", "nightly", None, None).unwrap();
        // A feed's file that cannot be read as a release is no "none".
        let dir = std::env::temp_dir().join(format!("xtask-newer-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(in_folder(&dir, "stable").unwrap().is_none());
        std::fs::write(dir.join("stable.json"), b"{}").unwrap();
        assert!(in_folder(&dir, "stable").is_err());
        let _ = std::fs::remove_dir_all(&dir);
        // What was put out and is not what is served is the command's failure.
        assert!(Published::seen("0.3.10-dev.7", "stable", Ok(release("0.3.10-dev.7", "c"))).served().is_ok());
        assert!(Published::seen("0.3.10-dev.7", "stable", Ok(out)).served().is_err());
        assert!(Published::seen("0.3.10-dev.7", "stable", Err(anyhow::anyhow!("refused"))).served().is_err());
    }

    /// PRJ-54: the newest eight stay, and what a release file names; an older version's own files go, anything else stays.
    #[test]
    fn the_development_feed_keeps_the_last_versions() {
        let dir = std::env::temp_dir().join(format!("xtask-prune-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for n in 1..=12 {
            let version = format!("0.3.10-dev.{n}");
            std::fs::create_dir_all(dir.join(&version)).unwrap();
            std::fs::write(dir.join(&version).join(format!("OrbitersSetup-{version}.exe")), b"x").unwrap();
        }
        std::fs::write(dir.join("0.3.10-dev.2").join("somebody's.txt"), b"x").unwrap();
        std::fs::create_dir_all(dir.join("macos").join("0.3.9")).unwrap();
        std::fs::write(dir.join("OrbitersSetup.exe"), b"x").unwrap();
        let mut gone: Vec<String> = prune_versions(&dir, KEPT, &["0.3.10-dev.1".into()]).into_iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        gone.sort();
        // (dev.10 to dev.12 are after dev.9, as versions are.)
        assert_eq!(gone, ["0.3.10-dev.3", "0.3.10-dev.4"]);
        let mut left: Vec<String> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with("0.")).collect();
        left.sort();
        assert_eq!(left, ["0.3.10-dev.1", "0.3.10-dev.10", "0.3.10-dev.11", "0.3.10-dev.12", "0.3.10-dev.2", "0.3.10-dev.5", "0.3.10-dev.6", "0.3.10-dev.7", "0.3.10-dev.8", "0.3.10-dev.9"]);
        assert!(dir.join("0.3.10-dev.1/OrbitersSetup-0.3.10-dev.1.exe").is_file(), "a release file names it");
        assert!(dir.join("0.3.10-dev.2/somebody's.txt").is_file() && dir.join("OrbitersSetup.exe").is_file() && dir.join("macos/0.3.9").is_dir());
        // The channel policy is no release file: it never stops the pruning (the development feed has one from now on).
        std::fs::write(dir.join("channels.json"), b"{}").unwrap();
        assert!(!prune(&dir, 9).is_empty(), "channels.json is not read as a release");
        // A release file that cannot be read may name any of them.
        std::fs::write(dir.join("nightly.json"), b"{}").unwrap();
        assert!(prune(&dir, 1).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Review CH-07: `--force` skips the ordering only; a nightly never goes out on stable (an old install would take it).
    #[test]
    fn even_forced_a_channel_takes_only_its_own_kind_of_version() {
        let nowhere = std::env::temp_dir().join("orbiters-xtask-no-dist");
        let files = release_files("0.3.13-nightly.70");
        let refused = made(&nowhere, &files, "0.3.13-nightly.70", "stable").expect_err("a nightly on stable");
        assert!(format!("{refused:#}").contains("not a stable version"), "{refused:#}");
        assert!(format!("{:#}", made(&nowhere, &release_files("0.3.13"), "0.3.13", "nightly").expect_err("a stable on nightly")).contains("not a nightly version"));
    }

    #[test]
    fn remote_words_are_quoted() {
        assert_eq!(quote("/srv/downloads/desktop"), "'/srv/downloads/desktop'");
        assert_eq!(quote("it's"), r"'it'\''s'");
    }
}
