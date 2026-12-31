//! Whether a request failed because this computer has no network. Nobody was asked then, so it may be tried again soon; a server
//! that answered, refused or did not answer in time keeps its whole wait. (The desktop's `streak::offline` is wider: it decides only
//! what the log says.)

/// How long without a network the short waits hold: then they grow again (a computer that is offline for the evening, or the name of
/// one server alone that is not found).
pub const SOON_FOR: std::time::Duration = std::time::Duration::from_secs(5 * 60);

/// The server's name was not found, or this computer's network is down. "Network unreachable" is not enough: of several addresses
/// a request says only how the last one failed (an IPv6 one without a route, after an IPv4 one that did not answer in time).
pub fn no_network(e: &ureq::Error) -> bool {
    match e {
        ureq::Error::HostNotFound => true,
        // Windows: no such host (11001), try again (11002), network down (10050). Elsewhere a name not found has no number.
        ureq::Error::Io(io) => matches!(io.raw_os_error(), Some(10050 | 11001 | 11002)) || io.kind() == std::io::ErrorKind::NetworkDown || no_name(io),
        _ => false,
    }
}

/// What the standard library says of a name that was not found, on a Mac and on Linux.
fn no_name(e: &std::io::Error) -> bool {
    e.raw_os_error().is_none() && e.to_string().starts_with("failed to lookup address information") // i18n: not shown (the system's words)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Error, ErrorKind};

    #[test]
    fn only_a_computer_without_a_network_is_without_one() {
        use std::net::ToSocketAddrs as _;
        // A name no server can have (64 letters): refused on this computer, asked of nobody.
        let lookup = ("x".repeat(64).as_str(), 80).to_socket_addrs().unwrap_err();
        assert!(no_network(&ureq::Error::Io(lookup)), "how this system says that a name is not found");
        assert!(no_network(&ureq::Error::HostNotFound) && no_network(&ureq::Error::Io(ErrorKind::NetworkDown.into())));
        for kind in [ErrorKind::NetworkUnreachable, ErrorKind::ConnectionRefused, ErrorKind::ConnectionReset, ErrorKind::TimedOut] {
            assert!(!no_network(&ureq::Error::Io(Error::from(kind))), "{kind}");
        }
        for other in [ureq::Error::Timeout(ureq::Timeout::Connect), ureq::Error::StatusCode(503), ureq::Error::StatusCode(429)] {
            assert!(!no_network(&other), "{other}");
        }
    }
}
