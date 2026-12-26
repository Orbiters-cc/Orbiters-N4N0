//! The worker's side of `orbiters_core::call` (one JSON object a line, commands on stdin, events on stdout): the
//! protocol's relay servers and candidates to WebRTC's and back, and what this side keeps out of what it hands the
//! other one.

use crate::tunnel::Route;
use orbiters_core::call::{IceCandidate, IceServer};
use rtc::ice::url::{ProtoType, SchemeType, Url};
use webrtc::peer_connection::{RTCIceCandidateInit, RTCIceServer};

/// The relay servers this WebRTC can use.
#[derive(Debug, Default)]
pub struct Servers {
    pub servers: Vec<RTCIceServer>,
    /// A TURN server is among them, over UDP or by a tunnel.
    pub relay: bool,
    /// TURN over TCP and TLS, by the credentials they take: webrtc-rs 0.21 allocates over UDP only, so these go through
    /// a [`tunnel`](crate::tunnel).
    pub tunnels: Vec<Tunnels>,
    /// STUN or TURN URLs left out: STUN over TLS, TURN without credentials, malformed ones (one URL WebRTC cannot read
    /// would cost every relay of the call).
    pub skipped: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tunnels {
    pub routes: Vec<Route>,
    pub username: String,
    pub credential: String,
}

/// The order the routes are tried in: plain TCP carries a little less than TLS, and 443 is the port strict networks leave open.
fn order(route: &Route) -> u8 {
    match (route.tls, route.port) {
        (false, 80) => 2,
        (false, _) => 0,
        (true, 443) => 1,
        (true, _) => 3,
    }
}

/// The servers of `list` WebRTC can use.
pub fn servers(list: &[IceServer]) -> Servers {
    let mut out = Servers::default();
    for server in list {
        let mut urls = Vec::new();
        let mut routes = Vec::new();
        let credentials = !server.username.is_empty() && !server.credential.is_empty();
        for raw in &server.urls {
            // A `?transport=udp` on a STUN URL is common and means nothing; WebRTC refuses it.
            let url = if raw.starts_with("stun:") { raw.split('?').next().unwrap_or(raw) } else { raw.as_str() };
            match Url::parse_url(url) {
                Ok(u) if u.scheme == SchemeType::Stun => urls.push(url.to_string()),
                Ok(u) if u.scheme == SchemeType::Turn && u.proto == ProtoType::Udp && credentials => {
                    out.relay = true;
                    urls.push(url.to_string());
                }
                Ok(u) if matches!(u.scheme, SchemeType::Turn | SchemeType::Turns) && u.proto == ProtoType::Tcp && credentials => {
                    out.relay = true;
                    routes.push(Route { host: u.host, port: u.port, tls: u.scheme == SchemeType::Turns });
                }
                _ => out.skipped += 1,
            }
        }
        if !routes.is_empty() {
            routes.sort_by_key(order);
            out.tunnels.push(Tunnels { routes, username: server.username.clone(), credential: server.credential.clone() });
        }
        if !urls.is_empty() {
            out.servers.push(RTCIceServer { urls, username: server.username.clone(), credential: server.credential.clone() });
        }
    }
    out
}

pub fn rtc_candidate(c: IceCandidate) -> RTCIceCandidateInit {
    RTCIceCandidateInit { candidate: c.candidate, sdp_mid: c.sdp_mid, sdp_mline_index: c.sdp_mline_index, username_fragment: c.username_fragment, url: None }
}

pub fn candidate(c: RTCIceCandidateInit) -> IceCandidate {
    IceCandidate { candidate: c.candidate, sdp_mid: c.sdp_mid, sdp_mline_index: c.sdp_mline_index, username_fragment: c.username_fragment }
}

/// `sdp` without its candidates: they go to the other side one by one, when the service chooses (never with the
/// offer of a call that only rings).
pub fn without_candidates(sdp: &str) -> String {
    sdp.split_inclusive('\n')
        .filter(|line| {
            let line = line.trim_start();
            !line.starts_with("a=candidate:") && !line.starts_with("a=end-of-candidates")
        })
        .collect()
}

/// Says in a description that whoever wrote it plays silence of its own while told so (`opus::Listener`). A line WebRTC does
/// not know is passed over, and an earlier version's answer never repeats it.
const LEAVES_SILENCE_OUT: &str = "a=x-orbiters-silence:left-out";
/// Says that whoever wrote it can connect the call again while it is on (`main`, a change of network).
const CONNECTS_AGAIN: &str = "a=x-orbiters-again:1";

/// `sdp` with what this version can do and WebRTC has no word for.
pub fn with_abilities(mut sdp: String) -> String {
    if !sdp.ends_with('\n') {
        sdp.push_str("\r\n");
    }
    sdp + LEAVES_SILENCE_OUT + "\r\n" + CONNECTS_AGAIN + "\r\n"
}

pub fn connects_again(sdp: &str) -> bool {
    sdp.lines().any(|line| line.trim() == CONNECTS_AGAIN)
}

pub fn leaves_silence_out(sdp: &str) -> bool {
    sdp.lines().any(|line| line.trim() == LEAVES_SILENCE_OUT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_this_version_can_do_is_said() {
        let sdp = "v=0\r\nm=audio 9 UDP/TLS/RTP/SAVPF 111\r\na=rtpmap:111 opus/48000/2\r\n";
        assert!(!leaves_silence_out(sdp) && !connects_again(sdp));
        let said = with_abilities(sdp.into());
        assert!(leaves_silence_out(&said) && connects_again(&said) && said.starts_with(sdp) && said.ends_with("\r\n"));
    }

    #[test]
    fn only_what_webrtc_here_can_use() {
        let list = vec![
            IceServer { urls: vec!["stun:stun.cloudflare.com:3478".into(), "stun:stun.cloudflare.com:53?transport=udp".into()], ..Default::default() },
            IceServer {
                urls: vec![
                    "turn:turn.cloudflare.com:3478?transport=udp".into(),
                    "turn:turn.cloudflare.com:3478?transport=tcp".into(),
                    "turns:turn.cloudflare.com:5349?transport=tcp".into(),
                    "turn:turn.cloudflare.com:53".into(),
                    "nonsense".into(),
                ],
                username: "u".into(),
                credential: "p".into(),
            },
            // TURN without credentials would refuse the whole configuration.
            IceServer { urls: vec!["turn:turn.example:3478".into()], ..Default::default() },
        ];
        let s = servers(&list);
        assert!(s.relay);
        assert_eq!(s.skipped, 2);
        let tunnels: Vec<_> = s.tunnels.iter().map(|t| (t.routes.iter().map(Route::name).collect::<Vec<_>>(), t.username.as_str(), t.credential.as_str())).collect();
        assert_eq!(tunnels, vec![(vec!["TCP 3478".to_string(), "TLS 5349".to_string()], "u", "p")]);
        assert_eq!(s.servers.len(), 2);
        assert_eq!(s.servers[0].urls, vec!["stun:stun.cloudflare.com:3478", "stun:stun.cloudflare.com:53"]);
        assert_eq!(s.servers[1].urls, vec!["turn:turn.cloudflare.com:3478?transport=udp", "turn:turn.cloudflare.com:53"]);
        assert_eq!((s.servers[1].username.as_str(), s.servers[1].credential.as_str()), ("u", "p"));
        // Every URL WebRTC is given parses, credentials included.
        for server in &s.servers {
            assert!(server.urls().is_ok(), "{server:?}");
        }
        let stun_only = servers(&list[..1]);
        assert!(!stun_only.relay && stun_only.tunnels.is_empty());
        // A relay over TLS alone is one a call can use.
        let tls = servers(&[IceServer { urls: vec!["turns:turn.example:443?transport=tcp".into()], username: "u".into(), credential: "p".into() }]);
        assert!(tls.relay && tls.servers.is_empty());
        assert!(servers(&[]).servers.is_empty());
    }

    #[test]
    fn descriptions_go_without_candidates() {
        let sdp = "v=0\r\no=- 1 1 IN IP4 0.0.0.0\r\nm=audio 9 UDP/TLS/RTP/SAVPF 111\r\na=mid:0\r\na=candidate:1 1 udp 2130706431 192.168.1.2 50000 typ host\r\n\
                   a=candidate:2 1 udp 1694498815 1.2.3.4 50001 typ srflx raddr 192.168.1.2 rport 50000\r\na=end-of-candidates\r\na=rtpmap:111 opus/48000/2\r\n";
        let out = without_candidates(sdp);
        assert_eq!(out, "v=0\r\no=- 1 1 IN IP4 0.0.0.0\r\nm=audio 9 UDP/TLS/RTP/SAVPF 111\r\na=mid:0\r\na=rtpmap:111 opus/48000/2\r\n");
        assert!(!out.contains("192.168"));
    }

    #[test]
    fn candidates_cross_unchanged() {
        let c = IceCandidate {
            candidate: "candidate:1 1 udp 1 1.2.3.4 9 typ relay".into(),
            sdp_mid: Some("0".into()),
            sdp_mline_index: Some(0),
            username_fragment: Some("ab".into()),
        };
        assert_eq!(candidate(rtc_candidate(c.clone())), c);
    }
}
