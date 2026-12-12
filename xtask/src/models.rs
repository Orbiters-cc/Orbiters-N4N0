//! `cargo xtask check-models`, run first by every release: Orbiters' copies of the speech models (the update feed's
//! `models` folder, [`voice_pins::MIRROR_FOLDER`]) are read whole and must be the pinned bytes (size and SHA-256), or
//! nothing is released; the publisher's files are looked at too (their size, by HEAD), and a drift there is said loudly without stopping the release (the app takes the
//! publisher's file only when it is the pinned one). Batch 1214: k2-fsa replaced Parakeet's archive on 2026-11-07 and every
//! install refused it for five weeks before anyone knew.

use crate::voice_pins::{Model, MIRROR_FOLDER, MODELS};

/// What a server said of one of the files: its HTTP status and size (`None`: it gave no size), and the SHA-256 of what it
/// sent when the file was read whole (Orbiters' copies; the publisher's are only asked their size).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Seen {
    Answered { status: u16, size: Option<u64>, sha256: Option<String> },
    Unreachable(String),
}

/// One model's verdict: a problem with Orbiters' copy stops the release; the publisher's only warns.
pub(crate) fn judge(model: &Model, mirror_url: &str, mirror: &Seen, upstream: &Seen) -> (Option<String>, Option<String>) {
    let pinned = model.expected.size;
    let described = |seen: &Seen| match seen {
        Seen::Answered { status, size: Some(size), sha256: Some(sha) } => format!("HTTP {status}, {size} bytes, SHA-256 {sha}"),
        Seen::Answered { status, size: Some(size), sha256: None } => format!("HTTP {status}, {size} bytes"),
        Seen::Answered { status, size: None, .. } => format!("HTTP {status}, no size given"),
        Seen::Unreachable(why) => format!("unreachable ({why})"),
    };
    let fine = |seen: &Seen| matches!(seen, Seen::Answered { status: 200, size: Some(size), .. } if *size == pinned);
    // Orbiters' copy is read whole: its bytes must be the pinned ones, not only their number.
    let same_bytes = matches!(mirror, Seen::Answered { sha256: Some(sha), .. } if Some(sha.as_str()) == model.expected.sha256);
    let error = (!(fine(mirror) && same_bytes)).then(|| {
        format!(
            "Orbiters' copy of {file} is not the pinned file: {mirror_url}: {said}; pinned {pinned} bytes, SHA-256 {sha}. Copy the pinned file there (docs/voice-models.md) before releasing.",
            file = model.mirror_file,
            said = described(mirror),
            sha = model.expected.sha256.unwrap_or("none"),
        )
    });
    let warning = (!fine(upstream)).then(|| {
        format!(
            "WARNING: the publisher's {url} drifted from the pin: {said}; pinned {pinned} bytes. Installs still come from Orbiters' copy; the fallback to the publisher is refused until the pin is updated.",
            url = model.upstream,
            said = described(upstream),
        )
    });
    (error, warning)
}

/// The publisher's file: its size, as a HEAD says.
fn seen(url: &str) -> Seen {
    match orbiters_update::net::head(url) {
        Ok((status, size)) => Seen::Answered { status, size, sha256: None },
        Err(e) => Seen::Unreachable(format!("{e:#}")),
    }
}

/// Orbiters' copy: read whole (never more than a byte past the pinned size) and hashed.
fn read_whole(url: &str, model: &Model) -> Seen {
    match orbiters_update::net::digest(url, model.expected.size) {
        Ok((status, size, sha)) => Seen::Answered { status, size: Some(size), sha256: (status == 200).then_some(sha) },
        Err(e) => Seen::Unreachable(format!("{e:#}")),
    }
}

/// Checks every model on the development server's copy (`dev`) or orbiters.cc's: the errors stop a release.
pub(crate) fn check(dev: bool) -> anyhow::Result<()> {
    let mirror = format!("{}/{MIRROR_FOLDER}", orbiters_update::feed_of(dev));
    println!("\n== The speech models' copies ({mirror})");
    let mut errors = Vec::new();
    for model in MODELS {
        let [(_, mirror_url), (_, upstream_url)] = model.sources(&mirror);
        let (on_mirror, upstream) = (read_whole(&mirror_url, &model), seen(&upstream_url));
        let (error, warning) = judge(&model, &mirror_url, &on_mirror, &upstream);
        if let Some(warning) = warning {
            eprintln!("{warning}");
        }
        match error {
            Some(error) => errors.push(error),
            None => println!("{}: {} bytes and their SHA-256, as pinned{}", model.mirror_file, model.expected.size, if matches!(upstream, Seen::Answered { status: 200, size: Some(s), .. } if s == model.expected.size) { " (the publisher's too)" } else { "" }),
        }
    }
    anyhow::ensure!(errors.is_empty(), "the speech models' copies are not ready:\n{}", errors.join("\n"));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voice_pins::ASR_MODEL;

    #[test]
    fn a_copy_of_another_size_stops_the_release_and_a_drifted_publisher_warns() {
        let size = ASR_MODEL.expected.size;
        let pinned = ASR_MODEL.expected.sha256.map(String::from);
        let ok = Seen::Answered { status: 200, size: Some(size), sha256: pinned.clone() };
        let head = Seen::Answered { status: 200, size: Some(size), sha256: None };
        assert_eq!(judge(&ASR_MODEL, "m", &ok, &head), (None, None));
        // The publisher's archive as k2-fsa replaced it the day before the pin was set (and the other way round).
        let drifted = Seen::Answered { status: 200, size: Some(size - 41_388), sha256: None };
        let (error, warning) = judge(&ASR_MODEL, "m", &ok, &drifted);
        assert!(error.is_none());
        let warning = warning.unwrap();
        assert!(warning.contains(&format!("{} bytes", size - 41_388)) && warning.contains(&format!("pinned {size} bytes")), "{warning}");
        let (error, _) = judge(&ASR_MODEL, "https://orbiters.cc/downloads/desktop/models/x", &drifted, &head);
        let error = error.unwrap();
        assert!(error.contains("https://orbiters.cc/downloads/desktop/models/x") && error.contains(&format!("pinned {size} bytes")), "{error}");
        // Missing, or not reachable at all: not released either.
        assert!(judge(&ASR_MODEL, "m", &Seen::Answered { status: 404, size: Some(9), sha256: None }, &head).0.is_some());
        assert!(judge(&ASR_MODEL, "m", &Seen::Unreachable("refused".into()), &head).0.unwrap().contains("unreachable (refused)"));
    }

    #[test]
    fn a_copy_of_the_right_length_and_other_bytes_stops_the_release() {
        let size = ASR_MODEL.expected.size;
        let changed = Seen::Answered { status: 200, size: Some(size), sha256: Some("0".repeat(64)) };
        let head = Seen::Answered { status: 200, size: Some(size), sha256: None };
        let error = judge(&ASR_MODEL, "m", &changed, &head).0.expect("other bytes are not released");
        assert!(error.contains(&"0".repeat(64)) && error.contains(ASR_MODEL.expected.sha256.unwrap()), "{error}");
        // Only a size (a HEAD) is not enough for Orbiters' copy.
        assert!(judge(&ASR_MODEL, "m", &head, &head).0.is_some());
    }

    #[test]
    fn a_copy_is_read_whole_and_hashed_from_a_server() {
        // A server on this computer sends a file of the pinned length and other bytes: read whole, its digest is the bytes'.
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}/x", listener.local_addr().unwrap().port());
        let body = vec![5u8; 3000];
        let sent = body.clone();
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let (mut request, mut byte) = (Vec::new(), [0u8; 1]);
            while !request.ends_with(b"\r\n\r\n") && socket.read(&mut byte).unwrap_or(0) == 1 {
                request.push(byte[0]);
            }
            let _ = socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", sent.len()).as_bytes());
            let _ = socket.write_all(&sent);
        });
        let model = Model { mirror_file: "x", upstream: "u", expected: crate::voice_pins::Expected { size: 3000, sha256: Some("aa") } };
        let seen = read_whole(&url, &model);
        server.join().unwrap();
        use sha2::Digest;
        let digest = format!("{:x}", sha2::Sha256::digest(&body));
        assert_eq!(seen, Seen::Answered { status: 200, size: Some(3000), sha256: Some(digest) });
        assert!(judge(&model, &url, &seen, &Seen::Answered { status: 200, size: Some(3000), sha256: None }).0.is_some());
    }
}
