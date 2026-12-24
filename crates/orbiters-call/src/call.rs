//! One call: a peer connection with one two-way Opus track. Sound comes in through [`Call::mic`] (mono, 48 kHz, any
//! chunk size, from any thread) and goes out through [`Call::speaker`]; whoever owns the call plugs a microphone and a
//! speaker there (the worker: `orbiters_sound::Duplex`; the loopback: a tone and a check).
//!
//! What the other side learns of this computer: with `relay_only`, the relay's address only (no other candidate is
//! gathered); otherwise also the address of the socket this side binds (the worker binds the interface of the
//! default route only, never VPNs or virtual adapters) and the public address it maps to. Never the address behind a
//! reflexive or relayed candidate, and nothing in the descriptions: their candidates go one by one as events, when
//! the service chooses.

use crate::opus::{FrameEncoder, Listener, FRAME, RATE};
use crate::protocol::{self, Servers};
use crate::rate::{self, Rate};
use crate::reports::{Reader, Reports};
use crate::tunnel::{Answered, Tunnel};
use bytes::Bytes;
use orbiters_core::call::{EndReason, IceCandidate};
use rtc::peer_connection::configuration::interceptor_registry::configure_rtcp_reports;
use rtc::peer_connection::configuration::media_engine::MIME_TYPE_OPUS;
use rtc::ice::mdns::MulticastDnsMode;
use rtc::peer_connection::configuration::setting_engine::SettingEngineBuilder;
use rtc::peer_connection::transport::RTCDtlsRole;
use rtc::rtp;
use rtc::statistics::report::{RTCStatsReport, RTCStatsReportEntry};
use rtc::statistics::stats::ice_candidate_pair::RTCIceCandidatePairStats;
use rtc::statistics::StatsSelector;
use rtc::rtp_transceiver::rtp_sender::{RTCRtpCodec, RTCRtpCodecParameters, RTCRtpCodingParameters, RTCRtpEncodingParameters, RtpCodecKind};
use std::collections::VecDeque;
use std::hash::{BuildHasher, Hasher};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc::UnboundedSender;
use tokio::sync::Notify;
use tokio::task::JoinHandle;
use webrtc::data_channel::DataChannel;
use webrtc::media_stream::track_local::static_rtp::TrackLocalStaticRTP;
use webrtc::media_stream::track_local::TrackLocal;
use webrtc::media_stream::track_remote::{TrackRemote, TrackRemoteEvent};
use webrtc::media_stream::{MediaStreamTrack, Track};
use webrtc::peer_connection::{
    MediaEngine, PeerConnection, PeerConnectionBuilder, PeerConnectionEventHandler, RTCConfigurationBuilder,
    RTCIceCandidateType, RTCIceGatheringState, RTCIceServer, RTCIceTransportPolicy, RTCPeerConnectionIceEvent, RTCPeerConnectionState, RTCSessionDescription,
    Registry,
};
use webrtc::rtp_transceiver::RtpSender;

/// Opus's usual payload type in WebRTC (browsers use it too).
const OPUS_PAYLOAD_TYPE: u8 = 111;
/// What the speaker queue may hold when nothing plays it (the worker's speaker keeps less itself).
const SPEAKER_MOST: usize = RATE;
/// What the microphone queue may hold when sending falls behind.
const MIC_MOST: usize = RATE / 2;
/// Without a sound from the microphone for this long (it failed, or went away), silence goes out in its place: the
/// other side keeps hearing a live call.
const MIC_SILENT_AFTER: Duration = Duration::from_millis(200);
/// Frames of silence sent at once for the time before (0.4 s): of a longer stall (a computer that slept, a starved task) only its end is
/// sent, as if the rest had been lost.
const SILENCE_MOST: u32 = 20;
/// What a stall is at most told as lost: the other side ends a call it hears nothing of for 15 s.
const LOST_MOST: u32 = 1000;
const FRAME_TIME: Duration = Duration::from_millis(20);

/// Which connection of which call: the call's number, and how many the call had before this one.
pub type Tag = (u64, u32);

/// What a call tells its owner, tagged with the connection's [`Tag`].
#[derive(Debug)]
pub enum PeerEvent {
    Candidate(IceCandidate),
    Connected,
    /// This side found all the candidates it will find.
    Gathered,
    Ended(EndReason),
}

/// The peaks since the last look (0..1): what was sent and what was heard.
#[derive(Default)]
pub struct Levels {
    mic: AtomicU32,
    remote: AtomicU32,
}

impl Levels {
    fn note(cell: &AtomicU32, peak: f32) {
        // Non-negative floats order like their bits.
        cell.fetch_max(peak.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }

    pub fn take(&self) -> (f32, f32) {
        (f32::from_bits(self.mic.swap(0, Ordering::Relaxed)), f32::from_bits(self.remote.swap(0, Ordering::Relaxed)))
    }
}

/// The way a connected call goes, and what went over it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Path {
    /// `directly`, or the relay and how it is reached.
    pub name: String,
    pub sent: u64,
    pub received: u64,
    /// There and back, in ms.
    pub round_trip: u32,
}

/// The candidates this side gathered, by kind (what a call that cannot connect says about the network).
#[derive(Default)]
pub struct Found {
    pub host: AtomicU32,
    pub reflexive: AtomicU32,
    pub relay: AtomicU32,
}

/// Sound to send: the microphone's thread pushes, the sending task takes whole frames. No allocation per chunk.
#[derive(Default)]
pub struct MicQueue {
    samples: Mutex<VecDeque<f32>>,
    ready: Notify,
}

impl MicQueue {
    pub fn push(&self, samples: &[f32]) {
        {
            let mut queue = self.samples.lock().unwrap();
            queue.extend(samples.iter().copied());
            let excess = queue.len().saturating_sub(MIC_MOST);
            queue.drain(..excess);
        }
        self.ready.notify_one();
    }
}

/// A call's sound at this end, whichever connection carries it.
#[derive(Clone, Default)]
pub struct Ends {
    /// Sound to send. Ignored until the call connects.
    pub mic: Arc<MicQueue>,
    /// Sound heard: mono, 48 kHz.
    pub speaker: Arc<Mutex<VecDeque<f32>>>,
    pub levels: Arc<Levels>,
    /// Silence goes out instead of the microphone while set.
    pub muted: Arc<AtomicBool>,
}

/// Neither side sending for this long: the time there and back measured meanwhile is WebRTC's own wait (`rate`).
const STILL: Duration = Duration::from_millis(100);

/// The longest time without a packet, sent or heard.
struct Flow(Mutex<(Instant, Duration)>);

impl Flow {
    fn new(now: Instant) -> Self {
        Self(Mutex::new((now, Duration::ZERO)))
    }

    fn touch(&self) {
        self.at(Instant::now());
    }

    fn at(&self, now: Instant) {
        let mut flow = self.0.lock().unwrap();
        flow.1 = flow.1.max(now.saturating_duration_since(flow.0));
        flow.0 = now;
    }

    /// It, since the last time this was asked.
    fn stood_still(&self) -> Duration {
        let flow = &mut *self.0.lock().unwrap();
        std::mem::take(&mut flow.1).max(flow.0.elapsed())
    }
}

/// One connection of a call.
pub struct Call {
    pub id: u64,
    pub round: u32,
    /// Where its sockets are bound.
    pub udp_addr: String,
    pub started: Instant,
    /// Only relay candidates are gathered and given.
    pub relay_only: bool,
    /// A TURN server this WebRTC can use was given.
    pub relay_given: bool,
    pub ends: Ends,
    pub found: Arc<Found>,
    /// The relay over TCP or TLS, each where WebRTC was told to find it.
    tunnels: Vec<Tunnel>,
    /// When the other side was last heard (an RTP packet), in ms after `started`.
    heard_at: Arc<AtomicU64>,
    flow: Arc<Flow>,
    pc: Arc<dyn PeerConnection>,
    track: Arc<TrackLocalStaticRTP>,
    sender: Arc<dyn RtpSender>,
    sending: bool,
    /// What the other side reports of our packets.
    pub reports: Arc<Reports>,
    /// What the voice takes now, in bits a second.
    pub bitrate: Arc<AtomicI32>,
    /// The other side plays silence of its own: it is not sent any.
    sparing: bool,
    /// The other side can connect this call again.
    pub again: bool,
    remote_set: bool,
    /// The other side's candidates that came before its description.
    early: Vec<IceCandidate>,
    tasks: Vec<JoinHandle<()>>,
}

#[derive(Clone)]
struct Handler {
    tag: Tag,
    events: UnboundedSender<(Tag, PeerEvent)>,
    started: Instant,
    relay_only: bool,
    speaker: Arc<Mutex<VecDeque<f32>>>,
    levels: Arc<Levels>,
    found: Arc<Found>,
    answered: Answered,
    heard_at: Arc<AtomicU64>,
    flow: Arc<Flow>,
    connected: Arc<AtomicBool>,
    ended: Arc<AtomicBool>,
}

#[async_trait::async_trait]
impl PeerConnectionEventHandler for Handler {
    async fn on_ice_candidate(&self, event: RTCPeerConnectionIceEvent) {
        let mut candidate = event.candidate;
        let count = match candidate.typ {
            RTCIceCandidateType::Relay => {
                self.answered.store(true, Ordering::Relaxed);
                &self.found.relay
            }
            // Only the relay's address leaves this computer (WebRTC gathers nothing else then: this is a guard).
            _ if self.relay_only => return,
            RTCIceCandidateType::Host => &self.found.host,
            _ => &self.found.reflexive,
        };
        count.fetch_add(1, Ordering::Relaxed);
        // The address behind a reflexive or relayed candidate is this computer's own, and of no use to the other
        // side (RFC 8445 keeps it for diagnostics): left out, as browsers do.
        if !candidate.related_address.is_empty() {
            candidate.related_address = "0.0.0.0".into(); // network: not a socket (what a candidate says it was related to)
            candidate.related_port = 0;
        }
        match candidate.to_json() {
            Ok(mut candidate) => {
                // The one m-line (BUNDLE): its mid is "0" as this side writes the offer and as browsers do.
                candidate.sdp_mid = Some("0".into());
                candidate.sdp_mline_index = Some(0);
                let _ = self.events.send((self.tag, PeerEvent::Candidate(protocol::candidate(candidate))));
            }
            Err(e) => eprintln!("call: unusable local candidate: {e}"),
        }
    }

    async fn on_ice_gathering_state_change(&self, state: RTCIceGatheringState) {
        if state == RTCIceGatheringState::Complete {
            let _ = self.events.send((self.tag, PeerEvent::Gathered));
        }
    }

    async fn on_connection_state_change(&self, state: RTCPeerConnectionState) {
        let event = match state {
            RTCPeerConnectionState::Connected if !self.connected.swap(true, Ordering::Relaxed) => PeerEvent::Connected,
            RTCPeerConnectionState::Failed if !self.ended.swap(true, Ordering::Relaxed) => PeerEvent::Ended(EndReason::Failed),
            RTCPeerConnectionState::Closed if !self.ended.swap(true, Ordering::Relaxed) => PeerEvent::Ended(EndReason::Closed),
            _ => return,
        };
        let _ = self.events.send((self.tag, event));
    }

    /// Calls carry sound only: a data channel the other side opens is closed at once, so nothing it sends piles up.
    async fn on_data_channel(&self, channel: Arc<dyn DataChannel>) {
        tokio::spawn(async move {
            let _ = channel.close().await;
        });
    }

    async fn on_track(&self, track: Arc<dyn TrackRemote>) {
        if track.kind().await != RtpCodecKind::Audio {
            return;
        }
        let (speaker, levels, heard_at, flow, started) = (self.speaker.clone(), self.levels.clone(), self.heard_at.clone(), self.flow.clone(), self.started);
        tokio::spawn(async move {
            let mut listener = match Listener::new() {
                Ok(d) => d,
                Err(e) => {
                    eprintln!("call: opus decoder: {e:#}");
                    return;
                }
            };
            let mut sound = Vec::with_capacity(FRAME * 2);
            // When the next frame of a silence the other side only told of is due.
            let mut due = tokio::time::Instant::now();
            loop {
                let mut over = 0;
                sound.clear();
                let event = if listener.quiet() { tokio::time::timeout_at(due, track.poll()).await.ok() } else { Some(track.poll().await) };
                match event {
                    Some(Some(TrackRemoteEvent::OnRtpPacket(packet))) => {
                        heard_at.store(started.elapsed().as_millis() as u64, Ordering::Relaxed);
                        flow.touch();
                        over = listener.packet(packet.header.sequence_number, packet.header.timestamp, &packet.payload, &mut sound);
                        due = tokio::time::Instant::now() + FRAME_TIME;
                    }
                    Some(Some(_)) => continue,
                    Some(None) => break,
                    None => {
                        listener.silence(&mut sound);
                        due += FRAME_TIME;
                    }
                }
                if sound.is_empty() {
                    continue;
                }
                Levels::note(&levels.remote, sound.iter().fold(0.0f32, |m, v| m.max(v.abs())));
                let mut queue = speaker.lock().unwrap();
                // (What of that silence was played already stays: the voice is that late.)
                for _ in 0..over as usize * FRAME {
                    if queue.pop_back_if(|v| *v == 0.0).is_none() {
                        break;
                    }
                }
                queue.extend(sound.iter().copied());
                let excess = queue.len().saturating_sub(SPEAKER_MOST);
                queue.drain(..excess);
            }
        });
    }
}

/// The frames of silence due at `now` since `last_sound`, which moves on by them, and those before them left out.
fn silence(last_sound: &mut Instant, now: Instant) -> (u32, u32) {
    let due = (now.saturating_duration_since(*last_sound).as_millis() / FRAME_TIME.as_millis()) as u32;
    *last_sound += FRAME_TIME * due;
    let sent = due.min(SILENCE_MOST);
    (sent, (due - sent).min(LOST_MOST))
}

/// The pair of addresses the call goes over.
fn pair_in_use(report: &RTCStatsReport) -> Option<&RTCIceCandidatePairStats> {
    let id = &report.transport()?.selected_candidate_pair_id;
    report.candidate_pairs().find(|p| p.stats.id == *id || (id.is_empty() && p.nominated))
}

fn random_u32() -> u32 {
    std::collections::hash_map::RandomState::new().build_hasher().finish() as u32
}

impl Call {
    /// A peer connection with one sendrecv Opus track, its UDP sockets bound on `udp_addr` (`0.0.0.0:0`: every
    /// interface; an address: that interface only). With `relay_only`, only relay candidates are gathered.
    pub async fn new(
        tag: Tag,
        servers: Servers,
        relay_only: bool,
        udp_addr: &str,
        ends: Ends,
        events: UnboundedSender<(Tag, PeerEvent)>,
    ) -> anyhow::Result<Self> {
        let relay_given = servers.relay;
        let mut ice_servers = servers.servers;
        let answered = Answered::default();
        let mut tunnels = Vec::new();
        // On the address the call itself is bound to; with none (no default route) there is no network to reach a relay by.
        if let Some(ip) = udp_addr.parse::<std::net::SocketAddr>().ok().map(|a| a.ip()).filter(|ip| !ip.is_unspecified()) {
            for given in servers.tunnels {
                match Tunnel::start(ip, given.routes, answered.clone()).await {
                    Ok(tunnel) => {
                        let urls = vec![format!("turn:{}?transport=udp", tunnel.addr)];
                        ice_servers.push(RTCIceServer { urls, username: given.username, credential: given.credential });
                        tunnels.push(tunnel);
                    }
                    Err(e) => eprintln!("call: no relay over TCP or TLS: {e}"),
                }
            }
        }
        let opus = RTCRtpCodec {
            mime_type: MIME_TYPE_OPUS.to_owned(),
            clock_rate: RATE as u32,
            // Opus is always written opus/48000/2 in SDP; what is sent is mono.
            channels: 2,
            sdp_fmtp_line: "minptime=10;useinbandfec=1".to_owned(),
            rtcp_feedback: vec![],
        };
        let mut media = MediaEngine::default();
        media.register_codec(RTCRtpCodecParameters { rtp_codec: opus.clone(), payload_type: OPUS_PAYLOAD_TYPE }, RtpCodecKind::Audio)?;
        // Reports only: the rest of WebRTC's defaults are a video's (packets asked for again, ten bandwidth reports a second),
        // and a voice at a steady rate has no use for them.
        let reports = Arc::new(Reports::default());
        let registry = configure_rtcp_reports(Registry::new()).with(Reader::slot(), Reader::new(reports.clone()));
        let started = Instant::now();
        let found = Arc::new(Found::default());
        let heard_at = Arc::new(AtomicU64::new(0));
        let flow = Arc::new(Flow::new(started));
        let handler = Handler {
            tag,
            events,
            started,
            relay_only,
            speaker: ends.speaker.clone(),
            levels: ends.levels.clone(),
            found: found.clone(),
            answered,
            heard_at: heard_at.clone(),
            flow: flow.clone(),
            connected: Arc::new(AtomicBool::new(false)),
            ended: Arc::new(AtomicBool::new(false)),
        };
        // The relay waits 2 s for a direct path to be found first, and an address first seen in a check 1 s (WebRTC's defaults);
        // where only the relay may be used, nothing waits.
        let at_once = relay_only.then_some(Duration::ZERO);
        let settings = SettingEngineBuilder::new()
            .with_relay_acceptance_min_wait(at_once)
            .with_prflx_acceptance_min_wait(at_once)
            // Ten seconds of checks, ten a second (WebRTC's: 1.4 s at five a second, which a bad network can lose whole).
            .with_ice_connection_attempts(Some(Duration::from_millis(100)), Some(100))
            // The caller begins the encryption: it is the last to know the path works, so its first message is not lost (the other
            // way round it was, and came again a second later).
            .with_answering_dtls_role(RTCDtlsRole::Server)
            // Off: WebRTC's default opens port 5353 on every interface for each call, to look up browsers' `.local` names, which no
            // N4N0 gives; Windows' firewall then asked the person about a program that needs no way in.
            .with_multicast_dns_mode(MulticastDnsMode::Disabled)
            .build();
        let policy = if relay_only { RTCIceTransportPolicy::Relay } else { RTCIceTransportPolicy::All };
        let pc: Arc<dyn PeerConnection> = Arc::new(
            PeerConnectionBuilder::new()
                .with_configuration(RTCConfigurationBuilder::new().with_ice_servers(ice_servers).with_ice_transport_policy(policy).build())
                .with_media_engine(media)
                .with_setting_engine(settings)
                .with_interceptor_registry(registry)
                .with_handler(Arc::new(handler))
                .with_udp_addrs(vec![udp_addr.to_owned()])
                .build()
                .await?,
        );
        let track = Arc::new(TrackLocalStaticRTP::new(
            MediaStreamTrack::new(
                "orbiters-call".to_owned(),
                "orbiters-call-voice".to_owned(),
                "voice".to_owned(),
                RtpCodecKind::Audio,
                vec![RTCRtpEncodingParameters {
                    rtp_coding_parameters: RTCRtpCodingParameters { ssrc: Some(random_u32()), ..Default::default() },
                    active: true,
                    codec: opus,
                    ..Default::default()
                }],
            ),
        ));
        let sender = match pc.add_track(track.clone() as Arc<dyn TrackLocal>).await {
            Ok(s) => s,
            Err(e) => {
                let _ = pc.close().await;
                return Err(e.into());
            }
        };
        // The track's own events are of no use here (the reports are read before: `reports`): read them so none pile up.
        let drain = {
            let track = track.clone();
            tokio::spawn(async move { while track.poll().await.is_some() {} })
        };
        Ok(Self {
            id: tag.0,
            round: tag.1,
            udp_addr: udp_addr.to_owned(),
            started,
            relay_only,
            relay_given,
            ends,
            found,
            tunnels,
            heard_at,
            flow,
            pc,
            track,
            sender,
            sending: false,
            reports,
            bitrate: Arc::new(AtomicI32::new(rate::FIRST)),
            sparing: false,
            again: false,
            remote_set: false,
            early: Vec::new(),
            tasks: vec![drain],
        })
    }

    /// The caller's offer, without candidates (they follow as events).
    pub async fn offer(&mut self) -> anyhow::Result<String> {
        let offer = self.pc.create_offer(None).await?;
        self.pc.set_local_description(offer).await?;
        self.local_sdp().await
    }

    /// The callee's answer to `offer`, without candidates (they follow as events).
    pub async fn answer(&mut self, offer: String) -> anyhow::Result<String> {
        self.able(&offer);
        self.pc.set_remote_description(RTCSessionDescription::offer(offer)?).await?;
        self.remote_ready().await;
        let answer = self.pc.create_answer(None).await?;
        self.pc.set_local_description(answer).await?;
        self.local_sdp().await
    }

    /// What the other side's description says it can do.
    fn able(&mut self, sdp: &str) {
        self.sparing = protocol::leaves_silence_out(sdp);
        self.again = protocol::connects_again(sdp);
    }

    /// The callee's answer, on the caller's side.
    pub async fn remote_answer(&mut self, sdp: String) -> anyhow::Result<()> {
        self.able(&sdp);
        self.pc.set_remote_description(RTCSessionDescription::answer(sdp)?).await?;
        self.remote_ready().await;
        Ok(())
    }

    pub async fn add_candidates(&mut self, candidates: Vec<IceCandidate>) {
        if !self.remote_set {
            self.early.extend(candidates);
            return;
        }
        let mut refused = 0;
        for candidate in candidates {
            if candidate.candidate.is_empty() {
                // End of candidates.
                continue;
            }
            if self.pc.add_ice_candidate(protocol::rtc_candidate(candidate)).await.is_err() {
                refused += 1;
            }
        }
        if refused > 0 {
            // Not the candidates themselves: they hold the other side's addresses.
            eprintln!("call: {refused} candidate(s) of the other side refused");
        }
    }

    async fn remote_ready(&mut self) {
        self.remote_set = true;
        let early = std::mem::take(&mut self.early);
        self.add_candidates(early).await;
    }

    /// This side's description, for the other side.
    pub async fn local_sdp(&self) -> anyhow::Result<String> {
        let sdp = self.pc.local_description().await.ok_or_else(|| anyhow::anyhow!("{}", orbiters_i18n::tr("no local description")))?.sdp;
        Ok(protocol::with_abilities(protocol::without_candidates(&sdp)))
    }

    /// How long nothing was heard from the other side (since `since`, when it connected, at the earliest).
    pub fn quiet_for(&self, since: Instant) -> Duration {
        let heard = self.started + Duration::from_millis(self.heard_at.load(Ordering::Relaxed));
        since.max(heard).elapsed()
    }

    /// The way the call goes now (`None` until it connects).
    pub async fn path(&self) -> Option<Path> {
        let report = self.pc.get_stats(Instant::now(), StatsSelector::None).await;
        let pair = pair_in_use(&report)?;
        // The library keeps its candidates under a longer name than its pairs call them by.
        let Some(RTCStatsReportEntry::LocalCandidate(mine)) = report.get(&format!("RTCLocalIceCandidate_{}", pair.local_candidate_id)) else { return None };
        let theirs = match report.get(&format!("RTCRemoteIceCandidate_{}", pair.remote_candidate_id)) {
            Some(RTCStatsReportEntry::RemoteCandidate(c)) => Some(c.candidate_type),
            _ => None,
        };
        let name = if mine.candidate_type == RTCIceCandidateType::Relay {
            match self.tunnels.iter().find(|t| mine.url.contains(&t.addr.to_string())).and_then(Tunnel::route) {
                Some(route) => format!("through the relay ({})", route.name()), // i18n: not shown (the log)
                None => "through the relay (UDP)".to_string(), // i18n: not shown (the log)
            }
        } else if theirs == Some(RTCIceCandidateType::Relay) {
            "through the other side's relay".to_string() // i18n: not shown (the log)
        } else {
            "directly".to_string()
        };
        Some(Path { name, sent: pair.bytes_sent, received: pair.bytes_received, round_trip: (pair.current_round_trip_time * 1000.0).round() as u32 })
    }

    /// Why a call that cannot connect fails: nothing found beyond this computer means the network blocks it.
    pub fn failure(&self) -> EndReason {
        let relays = self.found.relay.load(Ordering::Relaxed);
        let public = self.found.reflexive.load(Ordering::Relaxed);
        if (self.relay_only || self.relay_given) && relays == 0 && public == 0 {
            EndReason::Unreachable
        } else {
            EndReason::Failed
        }
    }

    /// Starts sending [`Call::mic`] (once connected): 20 ms Opus frames on the track, silence while the
    /// microphone gives nothing.
    pub async fn start_sending(&mut self) -> anyhow::Result<()> {
        if std::mem::replace(&mut self.sending, true) {
            return Ok(());
        }
        let ssrc = *self.track.ssrcs().await.first().ok_or_else(|| anyhow::anyhow!("{}", orbiters_i18n::tr("the track has no SSRC")))?;
        let parameters = self.sender.get_parameters().await?;
        let payload_type = parameters.rtp_parameters.codecs.first().map(|c| c.payload_type).ok_or_else(|| anyhow::anyhow!("{}", orbiters_i18n::tr("no codec was negotiated")))?;
        let mut encoder = FrameEncoder::new(self.sparing)?;
        let bitrate = self.bitrate.clone();
        let sent = Arc::new(AtomicU32::new(0));
        self.tasks.push(tokio::spawn({
            let (pc, reports, bitrate, sent, flow) = (self.pc.clone(), self.reports.clone(), bitrate.clone(), sent.clone(), self.flow.clone());
            async move {
                let mut rate = Rate::default();
                loop {
                    tokio::time::sleep(rate::EVERY).await;
                    let (lost, paused) = (reports.take(), flow.stood_still() > STILL);
                    if sent.swap(0, Ordering::Relaxed) < rate::ENOUGH {
                        // Silent: one packet lost of two says nothing.
                        continue;
                    }
                    let Some(lost) = lost else { continue };
                    let report = pc.get_stats(Instant::now(), StatsSelector::None).await;
                    // Measured on the way itself, every two seconds; 0 before the first answer.
                    let there_and_back = pair_in_use(&report).map(|p| p.current_round_trip_time).filter(|&t| t > 0.0);
                    let there_and_back = there_and_back.map(|t| Duration::from_secs_f64(t.min(60.0)));
                    let now = rate.look(lost, there_and_back, paused);
                    if bitrate.swap(now, Ordering::Relaxed) != now && cfg!(debug_assertions) {
                        eprintln!("call: now at {} kbit/s (lost {:.1} %, there and back {there_and_back:?})", now / 1000, lost * 100.0); // i18n: not shown (the log)
                    }
                }
            }
        }));
        let (track, flow, mic, muted, levels) =
            (self.track.clone(), self.flow.clone(), self.ends.mic.clone(), self.ends.muted.clone(), self.ends.levels.clone());
        self.tasks.push(tokio::spawn(async move {
            let mut packets = Vec::new();
            let mut sound = Vec::with_capacity(FRAME * 4);
            let mut failed = false;
            let mut last_sound = Instant::now();
            let mut sent_at = crate::opus::BITRATE;
            let mut lost = 0u32;
            let mut header = rtp::Header { version: 2, payload_type, ssrc, sequence_number: random_u32() as u16, timestamp: random_u32(), ..Default::default() };
            loop {
                let woken = tokio::time::timeout(MIC_SILENT_AFTER, mic.ready.notified()).await.is_ok();
                sound.clear();
                sound.extend(mic.samples.lock().unwrap().drain(..));
                if !sound.is_empty() {
                    last_sound = Instant::now();
                } else if !woken {
                    // Nothing from the microphone: the time it was silent goes out as silence.
                    let (due, before) = silence(&mut last_sound, Instant::now());
                    sound.resize(due as usize * FRAME, 0.0);
                    lost = before;
                }
                let wanted = bitrate.load(Ordering::Relaxed);
                if std::mem::replace(&mut sent_at, wanted) != wanted {
                    encoder.set_bitrate(wanted);
                }
                encoder.push(&sound, muted.load(Ordering::Relaxed), |sent| {
                    Levels::note(&levels.mic, sent.peak);
                    // The call's clock goes on across what is not sent; the numbers only across what counts as lost.
                    let lost = std::mem::take(&mut lost);
                    header.sequence_number = header.sequence_number.wrapping_add(1 + lost as u16);
                    header.timestamp = header.timestamp.wrapping_add((1 + lost + sent.left_out) * FRAME as u32);
                    packets.push(rtp::Packet { header: header.clone(), payload: Bytes::copy_from_slice(sent.data) });
                });
                sent.fetch_add(packets.len() as u32, Ordering::Relaxed);
                if !packets.is_empty() {
                    flow.touch();
                }
                for packet in packets.drain(..) {
                    if let Err(e) = track.write_rtp(packet).await {
                        // Once is enough (a closing connection refuses every packet).
                        if !std::mem::replace(&mut failed, true) {
                            eprintln!("call: send: {e}");
                        }
                    }
                }
            }
        }));
        Ok(())
    }

    /// Nothing more is taken from the microphone for this connection.
    pub fn stop_sending(&mut self) {
        for task in self.tasks.drain(..) {
            task.abort();
        }
    }

    pub async fn close(mut self) {
        self.stop_sending();
        if let Err(e) = self.pc.close().await {
            eprintln!("call: close: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_longest_stillness_is_told_once() {
        let start = Instant::now() - Duration::from_secs(1);
        let flow = Flow::new(start);
        for ms in [20, 40, 540, 560, 1000] {
            flow.at(start + Duration::from_millis(ms));
        }
        assert_eq!(flow.stood_still(), Duration::from_millis(500));
        flow.touch();
        assert!(flow.stood_still() < STILL);
        flow.at(start);
        assert!(flow.stood_still() >= Duration::from_secs(1), "still going on");
    }

    /// N4N-19: a sender that stalled sends no more than a moment of silence when it goes on, and then as much as time passes.
    #[test]
    fn a_stall_is_not_sent_as_silence_after_it() {
        let start = Instant::now();
        let mut last = start;
        // As it goes: the microphone gives nothing, 200 ms at a time.
        for i in 1..=10 {
            assert_eq!(silence(&mut last, start + MIC_SILENT_AFTER * i), (10, 0));
        }
        // Eight seconds' stall, then as before: what was said is as long as what passed.
        let after = start + Duration::from_secs(10);
        assert_eq!(silence(&mut last, after), (20, 380));
        assert_eq!(silence(&mut last, after + MIC_SILENT_AFTER), (10, 0));
        // A computer that slept.
        assert_eq!(silence(&mut last, after + Duration::from_secs(3600)), (20, LOST_MOST));
        assert_eq!(silence(&mut last, after + Duration::from_secs(3600) + MIC_SILENT_AFTER), (10, 0));
    }
}
