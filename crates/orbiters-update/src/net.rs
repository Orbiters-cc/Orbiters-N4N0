//! Fetching a channel's release and downloading its setup. Everything goes over HTTPS with the system's own TLS and
//! certificate store (ureq's native TLS, as everywhere in the app; on Linux and Android, rustls with Mozilla's roots, as
//! `orbiters_core::http_tls` there); plain HTTP is allowed to this computer only (a test feed). The release is trusted
//! for its signature, the setup for the size and SHA-256 the release gives.

use crate::{every_nightly, feed, offer_url, release_url, Artifact, Release, SignedRelease, DEFAULT_FEED};
use anyhow::Context as _;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use ureq::unversioned::transport::{Buffers, ConnectionDetails, Connector, NextTimeout, Transport};

/// Maximum HTTP attempts in a single download call before reporting failure (N17-resume / G44).
const DOWNLOAD_ATTEMPTS: usize = 3;
/// Short stop-aware backoffs between in-attempt Range resume retries.
const RETRY_BACKOFF: [Duration; 2] = [Duration::from_secs(1), Duration::from_secs(3)];

/// How many times longer the wait is where the server's name was not found.
const NO_NAME_WAITS: u32 = 5;

/// How long one request of a download may take for its bytes. A connection that froze ends there, and one that is only slow
/// goes on from what it has with the next request (a `Range`). Production 12-18..12-21: one install's downloads each brought
/// 24 KB and froze, and every try waited half an hour, three times over: 90 minutes for a failure.
const DOWNLOAD_SLICE: Duration = Duration::from_secs(120);
/// A connection that brings nothing at all for this long is cut, however much of its time is left (production 60176: each try
/// got 74 KB and then nothing, for the whole of [`DOWNLOAD_SLICE`]).
const NOTHING_FOR: Duration = Duration::from_secs(30);
/// [`DOWNLOAD_SLICE`] for a server that sends the file whole whatever is asked: it is never cut to start over.
const DOWNLOAD_WHOLE: Duration = Duration::from_secs(30 * 60);
/// A request that brought this much got somewhere: it does not count among [`DOWNLOAD_ATTEMPTS`].
const GOT_SOMEWHERE: u64 = 256 * 1024;
/// Requests of one download in all, however far each one got (four hours of [`DOWNLOAD_SLICE`]).
const DOWNLOAD_REQUESTS: usize = 120;

/// The largest release file read: a few kilobytes are expected.
const MAX_RELEASE: u64 = 256 * 1024;

fn agent() -> ureq::Agent {
    agent_waiting(NOTHING_FOR)
}

/// [`agent`], cutting a body that brings nothing for `quiet`.
fn agent_waiting(quiet: Duration) -> ureq::Agent {
    use ureq::unversioned::{
        resolver::DefaultResolver,
        transport::DefaultConnector,
    };
    use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
    let tls = if cfg!(any(target_os = "android", target_os = "linux")) {
        TlsConfig::builder().provider(TlsProvider::Rustls).root_certs(RootCerts::WebPki).build()
    } else {
        TlsConfig::builder().provider(TlsProvider::NativeTls).root_certs(RootCerts::PlatformVerifier).build()
    };
    let config = ureq::Agent::config_builder()
        .tls_config(tls)
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(Duration::from_secs(60)))
        // Long enough for a slow connection, never forever: a download cut short goes on from there next time.
        .timeout_recv_body(Some(Duration::from_secs(30 * 60)))
        .user_agent(format!("Orbiters-N4N0/{}", orbiters_version::get()))
        .build();
    ureq::Agent::with_parts(config, DefaultConnector::new().chain(Impatient(quiet)), DefaultResolver::default())
}

/// ureq's connections, with no wait of a body longer than this one: ureq has a limit for a whole body only.
#[derive(Debug)]
struct Impatient(Duration);

#[derive(Debug)]
struct ImpatientTransport<T>(T, Duration);

impl<T: Transport> Connector<T> for Impatient {
    type Out = ImpatientTransport<T>;

    fn connect(&self, _: &ConnectionDetails, chained: Option<T>) -> Result<Option<Self::Out>, ureq::Error> {
        Ok(chained.map(|t| ImpatientTransport(t, self.0)))
    }
}

impl<T: Transport> Transport for ImpatientTransport<T> {
    fn buffers(&mut self) -> &mut dyn Buffers {
        self.0.buffers()
    }

    fn transmit_output(&mut self, amount: usize, timeout: NextTimeout) -> Result<(), ureq::Error> {
        self.0.transmit_output(amount, timeout)
    }

    fn await_input(&mut self, mut timeout: NextTimeout) -> Result<bool, ureq::Error> {
        if timeout.reason == ureq::Timeout::RecvBody {
            timeout.after = self.1.min(*timeout.after).into();
        }
        self.0.await_input(timeout)
    }

    fn is_open(&mut self) -> bool {
        self.0.is_open()
    }

    fn is_tls(&self) -> bool {
        self.0.is_tls()
    }
}

/// Whether an address may be fetched: `https://`, or `http://` to this computer.
fn allowed(url: &str) -> bool {
    if url.starts_with("https://") {
        return true;
    }
    let Some(rest) = url.strip_prefix("http://") else { return false };
    ["localhost", "127.0.0.1", "[::1]"].iter().any(|host| rest.strip_prefix(host).is_some_and(|after| after.is_empty() || after.starts_with([':', '/'])))
}

/// The current release of `channel` on [`feed`], once its signature checks out against `key`: the one offered to every
/// install, or the newest nightly once [`crate::set_every_nightly`].
pub fn fetch_release(channel: &str, key: &[u8; 32]) -> anyhow::Result<Release> {
    fetch_release_at(&offer_url(&feed(), channel, every_nightly()), channel, key)
}

/// The release of `channel` that [`feed`] offers every install, whatever [`crate::set_every_nightly`] says (`cargo xtask`
/// saying what users get).
pub fn fetch_offered_release(channel: &str, key: &[u8; 32]) -> anyhow::Result<Release> {
    fetch_release_at(&release_url(&feed(), channel), channel, key)
}

fn fetch_release_at(url: &str, channel: &str, key: &[u8; 32]) -> anyhow::Result<Release> {
    let url = url.to_string();
    anyhow::ensure!(allowed(&url), "{}", orbiters_i18n::tr!("{url}: not an HTTPS address", url = url));
    let response = agent().get(&url).header("Cache-Control", "no-cache").call().with_context(|| url.clone())?;
    let bytes = response.into_body().with_config().limit(MAX_RELEASE).read_to_vec().with_context(|| url.clone())?;
    SignedRelease::open(&bytes, key, channel)
}

/// Whether a request got no answer from the server itself: the network (offline, a timeout, a connection cut) or a 5xx.
fn unreached(e: &ureq::Error) -> bool {
    match e {
        ureq::Error::StatusCode(status) => *status >= 500,
        ureq::Error::Io(_) | ureq::Error::Timeout(_) | ureq::Error::ConnectionFailed | ureq::Error::HostNotFound | ureq::Error::BodyStalled => true,
        // A handshake cut on the way, or answered by something in front of this network.
        #[cfg(not(any(target_os = "android", target_os = "linux")))]
        ureq::Error::NativeTls(_) => true,
        _ => false,
    }
}

/// The feed's channel policy ([`crate::channels::Policy`]: the default channel, the withdrawn versions, its serial), once
/// its signature checks out against `key`, with the file's bytes; [`Fetched::Missing`](crate::channels::Fetched) for a
/// feed that has none (404), [`Fetched::Unreached`](crate::channels::Fetched) when no answer came ([`unreached`]), and
/// [`Fetched::Failed`](crate::channels::Fetched) for anything else: what the install does then is
/// [`crate::channels::continue_policy`]'s.
pub fn fetch_policy(key: &[u8; 32]) -> crate::channels::Fetched {
    use crate::channels::{Fetched, PolicyFailure};
    let url = format!("{}/{}", feed().trim_end_matches('/'), crate::channels::POLICY_FILE);
    if !allowed(&url) {
        return Fetched::Failed(PolicyFailure::Address, orbiters_i18n::tr!("{url}: not an HTTPS address", url = url));
    }
    let response = match agent().get(&url).header("Cache-Control", "no-cache").call() {
        Ok(response) => response,
        Err(ureq::Error::StatusCode(404)) => return Fetched::Missing,
        Err(e) if unreached(&e) => return Fetched::Unreached(format!("{url}: {e}")),
        Err(ureq::Error::StatusCode(status)) => return Fetched::Failed(PolicyFailure::Status(status), format!("{url}: HTTP {status}")),
        Err(e) => return Fetched::Failed(PolicyFailure::Headers, format!("{url}: {e}")),
    };
    let bytes = match response.into_body().with_config().limit(MAX_RELEASE).read_to_vec() {
        Ok(bytes) => bytes,
        Err(e) if unreached(&e) => return Fetched::Unreached(format!("{url}: {e}")),
        Err(e) => return Fetched::Failed(PolicyFailure::Body, format!("{url}: {e}")),
    };
    let mut phase = PolicyFailure::Envelope;
    match crate::channels::SignedPolicy::open_noting(&bytes, key, &mut phase) {
        Ok(policy) => Fetched::Signed { policy, bytes },
        Err(e) => Fetched::Failed(phase, format!("{url}: {e:#}")),
    }
}

/// What a server says of a file without sending it (a HEAD, redirects followed): its HTTP status and the size it gives.
/// `cargo xtask` checks the speech models' copies with it before a release.
pub fn head(url: &str) -> anyhow::Result<(u16, Option<u64>)> {
    anyhow::ensure!(allowed(url), "{}", orbiters_i18n::tr!("{url}: not an HTTPS address", url = url));
    match agent().head(url).header("Cache-Control", "no-cache").call() {
        Ok(response) => {
            let size = response.headers().get("content-length").and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse().ok());
            Ok((response.status().as_u16(), size))
        }
        Err(ureq::Error::StatusCode(status)) => Ok((status, None)),
        Err(e) => Err(anyhow::Error::new(e).context(url.to_string())),
    }
}

/// A file read whole and hashed as it comes, never kept: its HTTP status, how many bytes came (at most `most` + 1: a larger
/// file is not read on) and their SHA-256 (lowercase hex). `cargo xtask` checks Orbiters' copies of the speech models with it
/// before a release: the bytes served, not only the size a server says.
pub fn digest(url: &str, most: u64) -> anyhow::Result<(u16, u64, String)> {
    anyhow::ensure!(allowed(url), "{}", orbiters_i18n::tr!("{url}: not an HTTPS address", url = url));
    let response = match agent().get(url).header("Cache-Control", "no-cache").call() {
        Ok(response) => response,
        Err(ureq::Error::StatusCode(status)) => return Ok((status, 0, String::new())),
        Err(e) => return Err(anyhow::Error::new(e).context(url.to_string())),
    };
    let status = response.status().as_u16();
    let mut reader = response.into_body().into_with_config().limit(most + 1).reader();
    let (mut hasher, mut read, mut buf) = (Sha256::new(), 0u64, vec![0u8; 1 << 20]);
    loop {
        let n = match reader.read(&mut buf) {
            Ok(n) => n,
            // Past the limit: larger than `most`, said as one byte more.
            Err(_) if read >= most => {
                read = most + 1;
                break;
            }
            Err(e) => return Err(anyhow::Error::new(e).context(url.to_string())),
        };
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        read += n as u64;
    }
    Ok((status, read, format!("{:x}", hasher.finalize())))
}

/// A file of the feed (`relative` to it), as served; `None` when the feed has none (404). Checking it is the caller's
/// (`cargo xtask simulate`).
pub fn fetch_file(relative: &str) -> anyhow::Result<Option<Vec<u8>>> {
    let url = format!("{}/{}", feed().trim_end_matches('/'), relative.trim_start_matches('/'));
    anyhow::ensure!(allowed(&url), "{}", orbiters_i18n::tr!("{url}: not an HTTPS address", url = url));
    match agent().get(&url).header("Cache-Control", "no-cache").call() {
        Ok(response) => Ok(Some(response.into_body().with_config().limit(MAX_RELEASE).read_to_vec().with_context(|| url.clone())?)),
        Err(ureq::Error::StatusCode(404)) => Ok(None),
        Err(e) => Err(anyhow::Error::new(e).context(url)),
    }
}

/// A channel's release as [`fetch_release`] checks it, with the signed file it came in (kept with a download, so that the
/// hand-over to the setup can check it again: review CH-02).
pub fn fetch_signed_release(channel: &str, key: &[u8; 32]) -> anyhow::Result<(Release, SignedRelease)> {
    let url = offer_url(&feed(), channel, every_nightly());
    anyhow::ensure!(allowed(&url), "{}", orbiters_i18n::tr!("{url}: not an HTTPS address", url = url));
    let response = agent().get(&url).header("Cache-Control", "no-cache").call().with_context(|| url.clone())?;
    let bytes = response.into_body().with_config().limit(MAX_RELEASE).read_to_vec().with_context(|| url.clone())?;
    let release = SignedRelease::open(&bytes, key, channel)?;
    let signed: SignedRelease = serde_json::from_slice(&bytes).with_context(|| url.clone())?;
    Ok((release, signed))
}

/// Whether asking for a release failed only because the channel has none here yet (`fetch_release`'s error), which is no
/// fault: a platform's first release is not out, say.
pub fn none_published(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| matches!(cause.downcast_ref::<ureq::Error>(), Some(ureq::Error::StatusCode(404))))
}

/// What a feed with no release of a channel answers ([`none_published`]).
pub fn no_release() -> ureq::Error {
    ureq::Error::StatusCode(404)
}

/// Where an update download is, and where it failed: what the log says of a failure (batch 1214, production 574:
/// "updates: NotFound (os 2)" said nothing of where). [`download_noting`] keeps it up to date; the error is unchanged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step(pub &'static str);

/// The step of a download asked to stop (the app quits): no failure to report.
pub const STOPPED: Step = Step("stopped"); // i18n: not shown (the log)

/// Downloads `artifact` (resolved against [`feed`]) to `to`, through `to` with `.part` added: a download that stopped
/// goes on from where it was, and only a whole file of the right size and SHA-256 takes `to`'s name. `progress` hears
/// the bytes there are of the size; `stop` ends it early (an error).
pub fn download(artifact: &Artifact, to: &Path, progress: impl FnMut(u64, u64), stop: &AtomicBool) -> anyhow::Result<()> {
    download_noting(artifact, to, progress, stop, &mut Step("starting")) // i18n: not shown (the log)
}

/// [`download`], with `step` saying where it is (where it failed, when it does).
pub fn download_noting(artifact: &Artifact, to: &Path, progress: impl FnMut(u64, u64), stop: &AtomicBool, step: &mut Step) -> anyhow::Result<()> {
    download_traced(artifact, to, progress, stop, step, &mut Transfer::default())
}

#[derive(Default, Debug)]
pub struct Transfer {
    pub status: Option<u16>,
    pub partial: u64,
    pub resumed: bool,
    pub received: u64,
    /// Every address asked, in turn: the last one is where it ended.
    pub asked: Vec<Asked>,
}

/// An address a download was asked of, and what answered there last: whose silence it was (production 60176: a feed that
/// answers everybody else). Only words of ours, for the log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Asked {
    /// "the feed" or "GitHub".
    pub from: &'static str,
    /// The kind of server that signed its answer; "no answer" before one came.
    pub server: &'static str,
    /// Whether the answer came through Cloudflare (its `cf-ray`), as the feed's does unless something stands before it.
    pub ray: bool,
    /// Bytes it brought.
    pub brought: u64,
}

impl Asked {
    fn new(from: &'static str) -> Self {
        Self { from, server: "no answer", ray: false, brought: 0 } // i18n: not shown (the log)
    }

    fn answered(&mut self, headers: &ureq::http::HeaderMap) {
        let server = headers.get("server").and_then(|v| v.to_str().ok()).unwrap_or_default().to_ascii_lowercase();
        // i18n: not shown (the log)
        self.server = match ["cloudflare", "azure", "github", "nginx", "apache", "squid", "zscaler"].into_iter().find(|known| server.contains(known)) {
            Some(known) => known,
            None if server.is_empty() => "unnamed",
            None => "another",
        };
        self.ray = headers.contains_key("cf-ray");
    }
}

/// The same file in our release on GitHub, for a release on orbiters.cc: `cargo xtask release` puts the same bytes there. No
/// other feed (a test's, the development environment's) nor another program's file has one.
fn on_github(artifact: &Artifact, feed: &str) -> Option<String> {
    let (folder, file) = artifact.url.rsplit_once('/')?;
    let version = folder.strip_prefix("macos/").unwrap_or(folder);
    let ours = feed.trim_end_matches('/') == DEFAULT_FEED
        && version.starts_with(|c: char| c.is_ascii_digit())
        && version.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
        && (file == format!("OrbitersSetup-{version}.exe") || file == crate::mac_archive_name(version));
    ours.then(|| format!("https://github.com/Orbiters-cc/Orbiters-N4N0/releases/download/desktop-v{version}/{file}"))
}

pub fn download_traced(artifact: &Artifact, to: &Path, progress: impl FnMut(u64, u64), stop: &AtomicBool, step: &mut Step, transfer: &mut Transfer) -> anyhow::Result<()> {
    download_with(agent(), artifact, to, progress, stop, step, transfer)
}

fn retryable_io(e: &std::io::Error) -> bool {
    use std::io::ErrorKind::*;
    matches!(e.kind(), UnexpectedEof | ConnectionReset | ConnectionAborted | TimedOut | BrokenPipe | Interrupted)
        || e.get_ref()
            .and_then(|inner| inner.downcast_ref::<ureq::Error>())
            .is_some_and(retryable_ureq)
}

fn retryable_ureq(e: &ureq::Error) -> bool {
    match e {
        ureq::Error::BodyStalled | ureq::Error::Timeout(_) | ureq::Error::ConnectionFailed => true,
        ureq::Error::Io(io) => retryable_io(io),
        _ => false,
    }
}

/// Whether the name of the server was not found, by an error of the network itself (Windows' "no such host" and "try again").
fn no_name(e: &ureq::Error) -> bool {
    matches!(e, ureq::Error::HostNotFound) || matches!(e, ureq::Error::Io(io) if matches!(io.raw_os_error(), Some(11001 | 11002)))
}

/// Sleeps for `delay` in short slices, returning `false` immediately if `stop` is raised.
fn wait_retry(delay: Duration, stop: &AtomicBool) -> bool {
    let started = Instant::now();
    while started.elapsed() < delay {
        if stop.load(Ordering::Relaxed) {
            return false;
        }
        let left = delay.saturating_sub(started.elapsed());
        std::thread::sleep(left.min(Duration::from_millis(25)));
    }
    !stop.load(Ordering::Relaxed)
}

/// Where what came of a download to `to` waits until it is whole: who gives it up for good removes it.
pub fn part_of(to: &Path) -> std::path::PathBuf {
    to.with_file_name(format!("{}.part", to.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()))
}

fn download_with(client: ureq::Agent, artifact: &Artifact, to: &Path, progress: impl FnMut(u64, u64), stop: &AtomicBool, step: &mut Step, transfer: &mut Transfer) -> anyhow::Result<()> {
    let second = on_github(artifact, &feed());
    download_with_policy(client, artifact, second, to, progress, stop, step, transfer, DOWNLOAD_ATTEMPTS, &RETRY_BACKOFF, DOWNLOAD_SLICE)
}

fn download_with_policy(
    client: ureq::Agent,
    artifact: &Artifact,
    // Where the same file is too, asked once the tries at its own address brought nothing.
    mut second: Option<String>,
    to: &Path,
    mut progress: impl FnMut(u64, u64),
    stop: &AtomicBool,
    step: &mut Step,
    transfer: &mut Transfer,
    attempts: usize,
    backoff: &[Duration],
    slice: Duration,
) -> anyhow::Result<()> {
    *transfer = Transfer::default();
    let mut url = artifact.resolve(&feed());
    transfer.asked.push(Asked::new("the feed")); // i18n: not shown (the log)
    *step = Step("checking the address"); // i18n: not shown (the log)
    anyhow::ensure!(allowed(&url), "{}", orbiters_i18n::tr!("{url}: not an HTTPS address", url = url));
    *step = Step("making the updates folder"); // i18n: not shown (the log)
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let part = part_of(to);
    let mut have = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
    if have > artifact.size {
        *step = Step("removing a part too large"); // i18n: not shown (the log)
        std::fs::remove_file(&part)?;
        have = 0;
    }
    let going = |step: &mut Step| {
        if stop.load(Ordering::Relaxed) {
            *step = STOPPED;
            anyhow::bail!("stopped"); // i18n: not shown (the log)
        }
        Ok(())
    };
    let mut hasher = Sha256::new();
    if have > 0 {
        // What came before counts, hashed again: the hash covers the whole file.
        *step = Step("reading the part again"); // i18n: not shown (the log)
        let mut file = std::fs::File::open(&part)?.take(have);
        let mut buf = vec![0u8; 1 << 20];
        loop {
            going(step)?;
            let n = file.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
        }
    }
    transfer.partial = have;
    transfer.received = have;
    progress(have, artifact.size);
    going(step)?;
    let max_attempts = attempts.max(1);
    // Requests in a row that got nowhere, and whether the server only ever sends the file whole.
    let (mut attempt, mut whole_only) = (0, false);
    // The other address was just turned to: its tries are its own.
    let mut turned = false;
    let mut asked_at = have;
    let got_somewhere = |have: u64, asked_at: u64, whole_only: bool| !whole_only && have >= asked_at.saturating_add(GOT_SOMEWHERE);
    // Whether to ask again after a try that broke off: the same address while it has tries left, then the other one.
    let mut again = |tries_left: bool, url: &mut String, whole_only: &mut bool, turned: &mut bool, transfer: &mut Transfer| {
        if tries_left {
            return true;
        }
        let Some(other) = second.take() else { return false };
        (*url, *whole_only, *turned) = (other, false, true);
        transfer.asked.push(Asked::new("GitHub"));
        true
    };
    'attempts: for nth in 0..DOWNLOAD_REQUESTS {
        if nth > 0 {
            attempt = if std::mem::take(&mut turned) || got_somewhere(have, asked_at, whole_only) { 0 } else { attempt + 1 };
        }
        if have >= artifact.size || attempt >= max_attempts {
            break;
        }
        asked_at = have;
        let delay = backoff.get(attempt).copied().unwrap_or(Duration::from_secs(1));
        *step = Step("asking for the file"); // i18n: not shown (the log)
        let mut request = client.get(&url).config().timeout_recv_body(Some(if whole_only { DOWNLOAD_WHOLE } else { slice })).build();
        if have > 0 && !whole_only {
            request = request.header("Range", &format!("bytes={have}-"));
        }
        let response = match request.call() {
            Ok(response) => response,
            Err(e) => {
                if let ureq::Error::StatusCode(status) = &e {
                    transfer.status = Some(*status);
                }
                // The network went (60246: with 25 of 148 MB there) or is not back yet (60222: 6 ms after the computer woke): a little later, and
                // of no other address.
                if no_name(&e) && attempt + 1 < max_attempts {
                    if !wait_retry(delay * NO_NAME_WAITS, stop) {
                        *step = STOPPED;
                        anyhow::bail!("stopped"); // i18n: not shown (the log)
                    }
                    continue 'attempts;
                }
                if retryable_ureq(&e) && again(attempt + 1 < max_attempts, &mut url, &mut whole_only, &mut turned, transfer) {
                    if !wait_retry(delay, stop) {
                        *step = STOPPED;
                        anyhow::bail!("stopped"); // i18n: not shown (the log)
                    }
                    continue 'attempts;
                }
                return Err(anyhow::Error::from(e).context(url.clone()));
            }
        };
        let status = response.status().as_u16();
        transfer.status = Some(status);
        if let Some(asked) = transfer.asked.last_mut() {
            asked.answered(response.headers());
        }
        anyhow::ensure!(status == 200 || status == 206, "{url}: HTTP {status}");
        let resumed = have > 0 && status == 206;
        transfer.resumed = resumed;
        if have > 0 && !resumed {
            // The server sends it whole: from the start, and the next time in the time a whole file takes.
            whole_only = true;
            hasher = Sha256::new();
            have = 0;
            transfer.received = 0;
            progress(0, artifact.size);
        }
        *step = Step("opening the part"); // i18n: not shown (the log)
        let file = std::fs::OpenOptions::new().create(true).write(true).append(resumed).truncate(!resumed).open(&part)?;
        let mut file = std::io::BufWriter::with_capacity(1 << 20, file);
        // At most what is left, and a byte more to see a larger file.
        let mut reader = response.into_body().into_with_config().limit(artifact.size - have + 1).reader();
        let mut buf = vec![0u8; 256 * 1024];
        loop {
            going(step)?;
            *step = Step("receiving"); // i18n: not shown (the log)
            let n = match reader.read(&mut buf) {
                Ok(n) => n,
                Err(io_err) => {
                    let retryable = retryable_io(&io_err);
                    // Flush & sync `.part` so any bytes already hashed are durable before a Range retry.
                    let synced = file.flush().and_then(|()| file.get_ref().sync_all());
                    drop(file);
                    let tries_left = attempt + 1 < max_attempts || got_somewhere(have, asked_at, whole_only);
                    if retryable && synced.is_ok() && again(tries_left, &mut url, &mut whole_only, &mut turned, transfer) {
                        going(step)?;
                        if !wait_retry(delay, stop) {
                            *step = STOPPED;
                            anyhow::bail!("stopped"); // i18n: not shown (the log)
                        }
                        continue 'attempts;
                    }
                    return Err(anyhow::Error::from(io_err).context(url.clone()));
                }
            };
            if n == 0 {
                break;
            }
            have += n as u64;
            transfer.received = have;
            if let Some(asked) = transfer.asked.last_mut() {
                asked.brought += n as u64;
            }
            if have > artifact.size {
                drop(file);
                let _ = std::fs::remove_file(&part);
                anyhow::bail!("{}", orbiters_i18n::tr!("{url}: larger than the release says", url = url));
            }
            hasher.update(&buf[..n]);
            *step = Step("writing the part"); // i18n: not shown (the log)
            file.write_all(&buf[..n])?;
            progress(have, artifact.size);
        }
        *step = Step("saving the part"); // i18n: not shown (the log)
        file.into_inner().map_err(|e| e.into_error())?.sync_all()?;
        let tries_left = attempt + 1 < max_attempts || got_somewhere(have, asked_at, whole_only);
        if have < artifact.size && again(tries_left, &mut url, &mut whole_only, &mut turned, transfer) {
            going(step)?;
            if !wait_retry(delay, stop) {
                *step = STOPPED;
                anyhow::bail!("stopped"); // i18n: not shown (the log)
            }
            continue 'attempts;
        }
        break;
    }
    *step = Step("checking its size"); // i18n: not shown (the log)
    anyhow::ensure!(have == artifact.size, "{}", orbiters_i18n::tr!("{url}: the download stopped at {have} of {size} bytes", url = url, have = have, size = artifact.size));
    *step = Step("checking its SHA-256"); // i18n: not shown (the log)
    if crate::hex(&hasher.finalize()) != artifact.sha256 {
        let _ = std::fs::remove_file(&part);
        anyhow::bail!("{}", orbiters_i18n::tr!("{url}: not the file the release names (its SHA-256 differs)", url = url));
    }
    // Stopped: nothing is published; the whole part stays for the next time.
    going(step)?;
    // In one step: an earlier file there is replaced by this one or stays.
    *step = Step("naming the setup"); // i18n: not shown (the log)
    name_it(|| std::fs::rename(&part, to), NAMING, stop, step)
}

/// How often, and how long apart, a checked download is given its name while another program has the file open, and the system's codes
/// that say so: Windows' "access denied" and "in use". Elsewhere no open file keeps a name from being given, and 5 is a failing disk.
const NAMING: (u32, Duration, &[i32]) = (20, Duration::from_millis(500), if cfg!(windows) { &[5, 32] } else { &[] });

/// Gives a checked download its name (`rename`), again for about ten seconds while a virus scanner or an indexer reads the new
/// file ([`NAMING`]). Whatever comes of it, the part stays whole.
fn name_it(mut rename: impl FnMut() -> std::io::Result<()>, (times, apart, held): (u32, Duration, &[i32]), stop: &AtomicBool, step: &mut Step) -> anyhow::Result<()> {
    let mut left = times;
    loop {
        match rename() {
            Err(e) if left > 0 && e.raw_os_error().is_some_and(|code| held.contains(&code)) => {
                left -= 1;
                if !wait_retry(apart, stop) {
                    *step = STOPPED;
                    anyhow::bail!("stopped"); // i18n: not shown (the log)
                }
            }
            done => return Ok(done?),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{generate_key, hex, STABLE};
    use std::io::{BufRead, BufReader};
    use std::net::{TcpListener, TcpStream};

    /// Issues cycle 2: the channel policy's read that got no answer (offline, a timeout, a 5xx) is told apart from one that
    /// did not check out, so that the log need not report it.
    #[test]
    fn no_answer_is_told_apart_from_a_refusal() {
        assert!(unreached(&ureq::Error::StatusCode(503)) && unreached(&ureq::Error::StatusCode(522)));
        assert!(unreached(&ureq::Error::Io(std::io::Error::from_raw_os_error(11001))) && unreached(&ureq::Error::HostNotFound));
        assert!(unreached(&ureq::Error::Timeout(ureq::Timeout::Global)));
        assert!(!unreached(&ureq::Error::StatusCode(403)) && !unreached(&ureq::Error::StatusCode(400)));
    }

    /// A small HTTP server on this computer: each path's body, a part of it for a `Range` request.
    fn serve(routes: Vec<(&'static str, Vec<u8>)>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let routes = routes.clone();
                std::thread::spawn(move || answer(stream, &routes));
            }
        });
        format!("http://{address}")
    }

    fn answer(mut stream: TcpStream, routes: &[(&str, Vec<u8>)]) {
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut first = String::new();
        reader.read_line(&mut first).unwrap();
        let path = first.split_whitespace().nth(1).unwrap_or_default().to_string();
        let mut from = None;
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                break;
            }
            if let Some(range) = line.to_ascii_lowercase().strip_prefix("range: bytes=") {
                from = range.trim().trim_end_matches('-').parse::<usize>().ok();
            }
        }
        let Some((_, body)) = routes.iter().find(|(p, _)| *p == path) else {
            let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            return;
        };
        if path.ends_with("whole-only") { from = None; }
        let head = match from {
            Some(start) => format!(
                "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {start}-{}/{}\r\nConnection: close\r\n\r\n",
                body.len() - start,
                body.len() - 1,
                body.len()
            ),
            None => format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()),
        };
        let _ = stream.write_all(head.as_bytes());
        if path.ends_with("stall") {
            let _ = stream.write_all(&body[..16]);
            std::thread::sleep(Duration::from_secs(2));
            return;
        }
        let _ = stream.write_all(&body[from.unwrap_or(0)..]);
    }

    #[test]
    fn policy_encoding_and_signature_failures_are_distinct() {
        use crate::channels::{PolicyFailure, SignedPolicy};
        let mut phase = PolicyFailure::Address;
        assert!(SignedPolicy::open_noting(b"bad", &[0;32], &mut phase).is_err());
        assert_eq!(phase, PolicyFailure::Envelope);
        let invalid = br#"{"policy":"{}","signature":"AAAA"}"#;
        assert!(SignedPolicy::open_noting(invalid, &[0;32], &mut phase).is_err());
        assert_eq!(phase, PolicyFailure::Signature);
    }

    #[test]
    fn a_channel_without_a_release_is_no_failure() {
        let not_there = anyhow::Error::from(ureq::Error::StatusCode(404)).context("https://orbiters.cc/downloads/desktop/macos/stable.json");
        assert!(none_published(&not_there));
        assert!(!none_published(&anyhow::Error::from(ureq::Error::StatusCode(500))));
        assert!(!none_published(&anyhow::anyhow!("signature")));
    }

    #[test]
    fn a_release_and_its_setup_come_from_the_feed() {
        let setup: Vec<u8> = (0..700_000u32).map(|i| (i % 251) as u8).collect();
        let (private, public) = generate_key().unwrap();
        let release = Release {
            data_format: 0,
            product: crate::PRODUCT.into(),
            channel: STABLE.into(),
            version: "1.2.3".into(),
            released: "2026-10-23T12:00:00Z".into(),
            commit: String::new(),
            notes: "Faster.".into(),
            installer: Artifact { url: "1.2.3/OrbitersSetup-1.2.3.exe".into(), sha256: hex(&Sha256::digest(&setup)), size: setup.len() as u64 },
        };
        let signed = serde_json::to_vec(&SignedRelease::sign(&release, &private).unwrap()).unwrap();
        let feed_file: &'static str = format!("/desktop/{}stable.json", crate::PLATFORM_FOLDER).leak();
        // The nightly channel as orbiters.cc serves it while the website holds installs on an older nightly: nightly.json
        // is the held version's file, ?newest=1 the newest one's.
        let nightly = |version: &str| Release { channel: crate::channels::NIGHTLY.into(), version: version.into(), ..release.clone() };
        let (held, newest) = (nightly("1.2.4-nightly.2"), nightly("1.2.4-nightly.3"));
        let held_file: &'static str = format!("/desktop/{}nightly.json", crate::PLATFORM_FOLDER).leak();
        let newest_file: &'static str = format!("{held_file}?{}", crate::NEWEST_QUERY).leak();
        let sign = |r: &Release| serde_json::to_vec(&SignedRelease::sign(r, &private).unwrap()).unwrap();
        let base = serve(vec![("/desktop/stall", setup.clone()), ("/desktop/whole-only", setup.clone()), (feed_file, signed), ("/desktop/1.2.3/OrbitersSetup-1.2.3.exe", setup.clone()), (held_file, sign(&held)), (newest_file, sign(&newest))]);
        // The only test here that reads the feed.
        std::env::set_var("ORBITERS_UPDATE_FEED", format!("{base}/desktop"));

        assert_eq!(fetch_release(STABLE, &public).unwrap(), release);
        let (_, stranger) = generate_key().unwrap();
        assert!(fetch_release(STABLE, &stranger).is_err(), "signed with another key");
        // What every install is offered, and the newest nightly once asked for (the "Get every nightly" setting, xtask).
        assert_eq!(fetch_release(crate::channels::NIGHTLY, &public).unwrap(), held);
        crate::set_every_nightly(true);
        assert_eq!(fetch_release(crate::channels::NIGHTLY, &public).unwrap(), newest);
        assert_eq!(fetch_signed_release(crate::channels::NIGHTLY, &public).unwrap().0, newest);
        assert_eq!(fetch_offered_release(crate::channels::NIGHTLY, &public).unwrap(), held);
        assert_eq!(fetch_release(STABLE, &public).unwrap(), release, "stable has no choice made on the server");
        crate::set_every_nightly(false);

        // A download cut short goes on from where it stopped.
        let dir = std::env::temp_dir().join(format!("orbiters-update-net-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let to = dir.join("OrbitersSetup-1.2.3.exe");
        std::fs::write(dir.join("OrbitersSetup-1.2.3.exe.part"), &setup[..100_000]).unwrap();
        let mut seen = Vec::new();
        download(&release.installer, &to, |have, _| seen.push(have), &AtomicBool::new(false)).unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), setup);
        assert_eq!(seen.first(), Some(&100_000), "went on from the part");
        assert_eq!(seen.last(), Some(&(setup.len() as u64)));
        assert!(!dir.join("OrbitersSetup-1.2.3.exe.part").exists());

        let mut transfer = Transfer::default();
        let stalled = Artifact { url: "stall".into(), ..release.installer.clone() };
        let mut step = Step("");
        let stopped = dir.join("stalled");
        assert!(download_with_policy(agent(), &stalled, None, &stopped, |_, _| {}, &AtomicBool::new(false), &mut step, &mut transfer, 1, &[], Duration::from_millis(300)).is_err());
        assert_eq!((step, transfer.status, transfer.received), (Step("receiving"), Some(200), 16));
        assert!(!stopped.exists());
        assert_eq!(std::fs::read(dir.join("stalled.part")).unwrap(), setup[..16]);
        download(&release.installer, &stopped, |_, _| {}, &AtomicBool::new(false)).unwrap();
        assert_eq!(std::fs::read(&stopped).unwrap(), setup);
        let whole_only = Artifact { url: "whole-only".into(), ..release.installer.clone() };
        std::fs::write(dir.join("reset.part"), b"obsolete").unwrap();
        let mut progress = Vec::new();
        download_traced(&whole_only, &dir.join("reset"), |n, _| progress.push(n), &AtomicBool::new(false), &mut Step(""), &mut transfer).unwrap();
        assert_eq!(&progress[..2], &[8, 0]);
        assert_eq!((transfer.status, transfer.partial, transfer.resumed, transfer.received), (Some(200), 8, false, setup.len() as u64));
        assert_eq!(std::fs::read(dir.join("reset")).unwrap(), setup);

        // Not the file the release names: refused, and nothing takes the name.
        let wrong = Artifact { sha256: "0".repeat(64), ..release.installer.clone() };
        let other = dir.join("other.exe");
        let mut step = Step("");
        let refused = download_noting(&wrong, &other, |_, _| {}, &AtomicBool::new(false), &mut step).unwrap_err();
        // The log has the step (batch 1214), the person the same words as before.
        assert_eq!(step, Step("checking its SHA-256"));
        assert!(refused.to_string().contains("SHA-256 differs"), "{refused:#}");
        assert!(!other.exists());
        // COR-13: stopped when everything is already here: nothing takes the name, and the part is kept for later.
        let whole = dir.join("whole.exe");
        std::fs::write(dir.join("whole.exe.part"), &setup).unwrap();
        let told = std::cell::Cell::new(false);
        assert!(download(&release.installer, &whole, |_, _| told.set(true), &AtomicBool::new(true)).is_err());
        assert!(!told.get() && !whole.exists() && dir.join("whole.exe.part").exists());
        // Stopped while the last of it comes.
        let stop = AtomicBool::new(false);
        assert!(download(&release.installer, &whole, |have, size| stop.store(have == size, Ordering::Relaxed), &stop).is_err());
        assert!(!whole.exists() && dir.join("whole.exe.part").exists());
        // COR-26: what was there stays while the new one cannot take its place (its part held by another program).
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            std::fs::write(&whole, b"the one before").unwrap();
            let held = std::fs::OpenOptions::new().read(true).share_mode(1 | 2).open(dir.join("whole.exe.part")).unwrap();
            assert!(download(&release.installer, &whole, |_, _| {}, &AtomicBool::new(false)).is_err());
            assert_eq!(std::fs::read(&whole).unwrap(), b"the one before");
            drop(held);
        }
        download(&release.installer, &whole, |_, _| {}, &AtomicBool::new(false)).unwrap();
        assert_eq!(std::fs::read(&whole).unwrap(), setup);
        // Stopped: an error, the part kept for later; told apart from a failure.
        let mut step = Step("");
        assert!(download_noting(&release.installer, &dir.join("stopped.exe"), |_, _| {}, &AtomicBool::new(true), &mut step).is_err());
        assert_eq!(step, STOPPED);
        // Production 574: "updates: NotFound (os 2)", and no step. The part gone before it is named (taken away by another
        // download's tidying): the step says so.
        let gone = dir.join("gone.exe");
        let vanish = AtomicBool::new(false);
        let mut step = Step("");
        let e = download_noting(&release.installer, &gone, |have, size| if have == size { let _ = std::fs::remove_file(dir.join("gone.exe.part")); vanish.store(true, Ordering::Relaxed); }, &AtomicBool::new(false), &mut step).unwrap_err();
        assert!(vanish.load(Ordering::Relaxed));
        assert_eq!(step, Step("naming the setup"), "{e:#}");
        assert_eq!(e.downcast_ref::<std::io::Error>().map(std::io::Error::kind), Some(std::io::ErrorKind::NotFound));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_https_or_this_computer() {
        assert!(allowed("https://orbiters.cc/downloads/desktop/stable.json"));
        assert!(allowed("http://127.0.0.1:8123/stable.json"));
        assert!(allowed("http://localhost/stable.json"));
        assert!(allowed("http://[::1]:80/stable.json"));
        assert!(!allowed("http://orbiters.cc/stable.json"));
        assert!(!allowed("http://127.0.0.1.example.com/stable.json"));
        assert!(!allowed("ftp://orbiters.cc/stable.json"));
    }

    /// N17-resume (G44): an abrupt mid-body socket close (`UnexpectedEof`) flushes `.part` and immediately retries
    /// with `Range: bytes={have}-`, completing on `206 Partial Content` with valid SHA-256 and `transfer.resumed == true`.
    #[test]
    fn mid_body_unexpected_eof_resumes_immediately_with_range_and_verifies_sha256() {
        use std::sync::{atomic::AtomicUsize, Arc};
        let setup: Vec<u8> = (0..400_000u32).map(|i| ((i * 31) % 251) as u8).collect();
        let half = setup.len() / 2;
        let requests = Arc::new(AtomicUsize::new(0));
        let body = Arc::new(setup.clone());
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let reqs_server = requests.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let reqs = reqs_server.clone();
                let body = body.clone();
                std::thread::spawn(move || {
                    let mut stream = stream;
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let mut first = String::new();
                    if reader.read_line(&mut first).unwrap_or(0) == 0 {
                        return;
                    }
                    let mut from = None;
                    loop {
                        let mut line = String::new();
                        if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                            break;
                        }
                        if let Some(range) = line.to_ascii_lowercase().strip_prefix("range: bytes=") {
                            from = range.trim().trim_end_matches('-').parse::<usize>().ok();
                        }
                    }
                    let attempt = reqs.fetch_add(1, Ordering::SeqCst);
                    if attempt == 0 {
                        // First attempt: send full Content-Length, write half the body, and abruptly drop socket.
                        let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                        let _ = stream.write_all(head.as_bytes());
                        let _ = stream.write_all(&body[..half]);
                        let _ = stream.flush();
                        let _ = stream.shutdown(std::net::Shutdown::Both);
                    } else {
                        let start = from.expect("retry must send Range header");
                        assert_eq!(start, half, "Range resume must start right where .part ended");
                        let head = format!(
                            "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {start}-{}/{}\r\nConnection: close\r\n\r\n",
                            body.len() - start,
                            body.len() - 1,
                            body.len()
                        );
                        let _ = stream.write_all(head.as_bytes());
                        let _ = stream.write_all(&body[start..]);
                        let _ = stream.flush();
                    }
                });
            }
        });

        let dir = std::env::temp_dir().join(format!("orbiters-update-resume-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir_all(&dir).unwrap();
        let to = dir.join("OrbitersSetup-resume.exe");
        let artifact = Artifact {
            url: format!("http://{addr}/OrbitersSetup-resume.exe"),
            sha256: hex(&Sha256::digest(&setup)),
            size: setup.len() as u64,
        };
        let mut step = Step("starting");
        let mut transfer = Transfer::default();
        download_traced(&artifact, &to, |_, _| {}, &AtomicBool::new(false), &mut step, &mut transfer).unwrap();
        assert_eq!(requests.load(Ordering::SeqCst), 2, "must succeed on immediate Range retry");
        assert!(transfer.resumed, "transfer.resumed must be true after 206 Range resume");
        assert_eq!(transfer.status, Some(206));
        assert_eq!(transfer.received, setup.len() as u64);
        assert_eq!(std::fs::read(&to).unwrap(), setup);
        assert!(!dir.join("OrbitersSetup-resume.exe.part").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// N17-resume (G44): persistent zero-progress `UnexpectedEof` exhausts bounded retries cleanly without hanging,
    /// and `stop` cancels backoff immediately with `step == STOPPED`.
    #[test]
    fn persistent_zero_progress_eof_exhausts_retries_cleanly_and_respects_stop() {
        use std::sync::{atomic::AtomicUsize, Arc};
        let requests = Arc::new(AtomicUsize::new(0));
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let reqs_server = requests.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let reqs = reqs_server.clone();
                std::thread::spawn(move || {
                    let mut stream = stream;
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let mut line = String::new();
                    while reader.read_line(&mut line).unwrap_or(0) > 0 && line != "\r\n" {
                        line.clear();
                    }
                    reqs.fetch_add(1, Ordering::SeqCst);
                    let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 10000\r\nConnection: close\r\n\r\n");
                    let _ = stream.flush();
                    let _ = stream.shutdown(std::net::Shutdown::Both);
                });
            }
        });

        let dir = std::env::temp_dir().join(format!("orbiters-update-eof-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir_all(&dir).unwrap();
        let to = dir.join("OrbitersSetup-eof.exe");
        let artifact = Artifact {
            url: format!("http://{addr}/OrbitersSetup-eof.exe"),
            sha256: "0".repeat(64),
            size: 10_000,
        };

        let mut step = Step("starting");
        let mut transfer = Transfer::default();
        let res = download_with_policy(
            agent(),
            &artifact,
            None,
            &to,
            |_, _| {},
            &AtomicBool::new(false),
            &mut step,
            &mut transfer,
            DOWNLOAD_ATTEMPTS,
            &[Duration::from_millis(10), Duration::from_millis(20)],
            DOWNLOAD_SLICE,
        );
        assert!(res.is_err());
        assert_eq!(requests.load(Ordering::SeqCst), DOWNLOAD_ATTEMPTS, "retries must be bounded to DOWNLOAD_ATTEMPTS");
        assert_eq!(transfer.received, 0);
        assert!(!to.exists());

        // Stop raised during retry backoff cancels immediately with STOPPED and sends no second attempt.
        requests.store(0, Ordering::SeqCst);
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = stop.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(60));
            stop_bg.store(true, Ordering::Relaxed);
        });
        let started = Instant::now();
        let mut step = Step("starting");
        let mut transfer = Transfer::default();
        let res = download_with_policy(
            agent(),
            &artifact,
            None,
            &to,
            |_, _| {},
            &stop,
            &mut step,
            &mut transfer,
            DOWNLOAD_ATTEMPTS,
            &[Duration::from_secs(5), Duration::from_secs(5)],
            DOWNLOAD_SLICE,
        );
        assert!(res.is_err());
        assert_eq!(step, STOPPED, "stop during backoff must end as STOPPED");
        assert_eq!(requests.load(Ordering::SeqCst), 1, "no second attempt after stop during backoff");
        assert!(started.elapsed() < Duration::from_secs(2), "stop must interrupt retry backoff promptly");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A server that sends `each` bytes of what is asked, then holds the connection open and sends nothing more.
    fn freezing(file: Vec<u8>, each: usize, requests: std::sync::Arc<std::sync::atomic::AtomicUsize>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let (file, requests) = (file.clone(), requests.clone());
                std::thread::spawn(move || {
                    let mut from = None;
                    for line in BufReader::new(stream.try_clone().unwrap()).lines().map_while(Result::ok).take_while(|l| !l.is_empty()) {
                        if let Some(range) = line.to_ascii_lowercase().strip_prefix("range: bytes=") {
                            from = range.trim_end_matches('-').parse::<usize>().ok();
                        }
                    }
                    requests.fetch_add(1, Ordering::SeqCst);
                    let status = if from.is_some() { "206 Partial Content" } else { "200 OK" };
                    let rest = &file[from.unwrap_or(0)..];
                    let _ = stream.write_all(format!("HTTP/1.1 {status}\r\nServer: cloudflare\r\nContent-Length: {}\r\n\r\n", rest.len()).as_bytes());
                    let _ = stream.write_all(&rest[..each.min(rest.len())]);
                    std::thread::sleep(Duration::from_secs(60));
                });
            }
        });
        format!("http://{address}/setup.exe")
    }

    /// Production 60336: a download whole and checked could not be named while a scanner read it, and waited half an hour for the next look.
    #[test]
    fn a_checked_download_another_program_reads_is_named_once_it_is_let_go() {
        let (go_on, apart) = (AtomicBool::new(false), Duration::from_millis(1));
        let named = |code: i32, busy: u32, stop: &AtomicBool| {
            let (mut asked, mut step) = (0, Step(""));
            let done = name_it(|| { asked += 1; if asked <= busy { Err(std::io::Error::from_raw_os_error(code)) } else { Ok(()) } }, (3, apart, &[5, 32]), stop, &mut step);
            (done.is_ok(), asked, step == STOPPED)
        };
        assert_eq!((named(32, 2, &go_on), named(5, 3, &go_on)), ((true, 3, false), (true, 4, false)));
        assert_eq!(named(32, 9, &go_on), (false, 4, false), "not without end");
        assert_eq!(named(2, 1, &go_on), (false, 1, false), "a file that is gone does not come back");
        assert_eq!(named(32, 9, &AtomicBool::new(true)), (false, 1, true), "a stop is heard while it waits");
        assert_eq!(NAMING.2.contains(&5), cfg!(windows), "a failing disk elsewhere: said at once");
    }

    /// Production 60176: a feed whose every connection brings 74 KB and then nothing. Each is cut long before its time is
    /// over, and the other address goes on from what came.
    #[test]
    fn a_feed_that_goes_silent_is_left_for_the_same_file_elsewhere() {
        use std::sync::{atomic::AtomicUsize, Arc};
        const EACH: usize = 74 * 1024;
        let file: Vec<u8> = (0..1_500_000u32).map(|i| (i % 251) as u8).collect();
        let dir = std::env::temp_dir().join(format!("orbiters-update-silent-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (feed, other) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let artifact = Artifact { url: freezing(file.clone(), EACH, feed.clone()), sha256: hex(&Sha256::digest(&file)), size: file.len() as u64 };
        let second = Some(freezing(file.clone(), usize::MAX, other.clone()));
        let (to, (done, ended)) = (dir.join("setup"), std::sync::mpsc::channel());
        std::thread::spawn(move || {
            let mut transfer = Transfer::default();
            let client = agent_waiting(Duration::from_millis(300));
            let got = download_with_policy(client, &artifact, second, &to, |_, _| {}, &AtomicBool::new(false), &mut Step(""), &mut transfer, DOWNLOAD_ATTEMPTS, &[Duration::from_millis(5); 2], DOWNLOAD_SLICE);
            let _ = done.send((got.map_err(|e| format!("{e:#}")), transfer));
        });
        let (got, transfer) = ended.recv_timeout(Duration::from_secs(20)).expect("a silent connection is cut");
        got.unwrap();
        assert_eq!((feed.load(Ordering::SeqCst), other.load(Ordering::SeqCst)), (DOWNLOAD_ATTEMPTS, 1));
        let brought = (DOWNLOAD_ATTEMPTS * EACH) as u64;
        let asked = |from, brought| Asked { from, server: "cloudflare", ray: false, brought };
        assert_eq!(transfer.asked, [asked("the feed", brought), asked("GitHub", file.len() as u64 - brought)]);
        assert_eq!(std::fs::read(dir.join("setup")).unwrap(), file);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_a_release_on_the_default_feed_is_on_github_too() {
        let at = |url: &str, feed: &str| on_github(&Artifact { url: url.into(), sha256: String::new(), size: 1 }, feed);
        let ours = "https://github.com/Orbiters-cc/Orbiters-N4N0/releases/download/desktop-v";
        assert_eq!(at("0.3.18/OrbitersSetup-0.3.18.exe", DEFAULT_FEED), Some(format!("{ours}0.3.18/OrbitersSetup-0.3.18.exe")));
        let mac = "0.3.19-nightly.11/Orbiters-N4N0-0.3.19-nightly.11-macos-arm64.zip";
        assert_eq!(at(&format!("macos/{mac}"), DEFAULT_FEED), Some(format!("{ours}{mac}")));
        assert_eq!(at("0.3.18/OrbitersSetup-0.3.18.exe", crate::DEVELOPMENT_FEED), None);
        assert_eq!(at("https://github.com/someone/tool/releases/download/1.0/tool.exe", DEFAULT_FEED), None);
    }

    /// Production 12-18..12-21 (39 reports, 5,405 s each): a network whose every connection brings 24 KB and freezes. Each
    /// request ends after its slice, three that got nowhere end the download, and a connection that freezes later but
    /// brings something every time goes on to the end, however many requests it takes.
    #[test]
    fn a_frozen_connection_ends_and_a_slow_one_goes_on() {
        use std::sync::{atomic::AtomicUsize, Arc};
        let file: Vec<u8> = (0..1_500_000u32).map(|i| (i % 251) as u8).collect();
        let dir = std::env::temp_dir().join(format!("orbiters-update-frozen-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let get = |each: usize, name: &str| {
            let requests = Arc::new(AtomicUsize::new(0));
            let artifact = Artifact { url: freezing(file.clone(), each, requests.clone()), sha256: hex(&Sha256::digest(&file)), size: file.len() as u64 };
            let (to, (done, ended)) = (dir.join(name), std::sync::mpsc::channel());
            std::thread::spawn(move || {
                let mut transfer = Transfer::default();
                let got = download_with_policy(agent(), &artifact, None, &to, |_, _| {}, &AtomicBool::new(false), &mut Step(""), &mut transfer, DOWNLOAD_ATTEMPTS, &[Duration::from_millis(5); 2], Duration::from_millis(700));
                let _ = done.send((got.is_ok(), transfer.received));
            });
            let (ok, received) = ended.recv_timeout(Duration::from_secs(40)).expect("the download ends");
            (ok, received, requests.load(Ordering::SeqCst))
        };
        assert_eq!(get(24 * 1024, "frozen"), (false, 3 * 24 * 1024, DOWNLOAD_ATTEMPTS));
        let (ok, received, requests) = get(300_000, "slow");
        assert!(ok && received == file.len() as u64 && requests == 5, "{ok} {received} {requests}");
        assert_eq!(std::fs::read(dir.join("slow")).unwrap(), file);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
