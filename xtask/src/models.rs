//! `cargo xtask check-models`, run first by every release: Orbiters' copies of the speech models (the update feed's
//! `models` folder, [`voice_pins::MIRROR_FOLDER`]) must be served with the pinned size, or nothing is released; the
//! publisher's files are looked at too, and a drift there is said loudly without stopping the release (the app takes the
//! publisher's file only when it is the pinned one). Batch 1214: k2-fsa replaced Parakeet's archive on 2026-11-07 and every
//! install refused it for five weeks before anyone knew.

use crate::voice_pins::{Model, MIRROR_FOLDER, MODELS};

/// What a server said of one of the files: its HTTP status and size (`None`: it could not be asked, or gave no size).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Seen {
    Answered { status: u16, size: Option<u64> },
    Unreachable(String),
}

/// One model's verdict: a problem with Orbiters' copy stops the release; the publisher's only warns.
pub(crate) fn judge(model: &Model, mirror_url: &str, mirror: &Seen, upstream: &Seen) -> (Option<String>, Option<String>) {
    let pinned = model.expected.size;
    let described = |seen: &Seen| match seen {
        Seen::Answered { status, size: Some(size) } => format!("HTTP {status}, {size} bytes"),
        Seen::Answered { status, size: None } => format!("HTTP {status}, no size given"),
        Seen::Unreachable(why) => format!("unreachable ({why})"),
    };
    let fine = |seen: &Seen| matches!(seen, Seen::Answered { status: 200, size: Some(size) } if *size == pinned);
    let error = (!fine(mirror)).then(|| {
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

fn seen(url: &str) -> Seen {
    match orbiters_update::net::head(url) {
        Ok((status, size)) => Seen::Answered { status, size },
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
        let (on_mirror, upstream) = (seen(&mirror_url), seen(&upstream_url));
        let (error, warning) = judge(&model, &mirror_url, &on_mirror, &upstream);
        if let Some(warning) = warning {
            eprintln!("{warning}");
        }
        match error {
            Some(error) => errors.push(error),
            None => println!("{}: {} bytes, as pinned{}", model.mirror_file, model.expected.size, if matches!(upstream, Seen::Answered { status: 200, size: Some(s) } if s == model.expected.size) { " (the publisher's too)" } else { "" }),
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
        let ok = Seen::Answered { status: 200, size: Some(size) };
        assert_eq!(judge(&ASR_MODEL, "m", &ok, &ok), (None, None));
        // The publisher's archive as k2-fsa replaced it the day before the pin was set (and the other way round).
        let drifted = Seen::Answered { status: 200, size: Some(size - 41_388) };
        let (error, warning) = judge(&ASR_MODEL, "m", &ok, &drifted);
        assert!(error.is_none());
        let warning = warning.unwrap();
        assert!(warning.contains(&format!("{} bytes", size - 41_388)) && warning.contains(&format!("pinned {size} bytes")), "{warning}");
        let (error, _) = judge(&ASR_MODEL, "https://orbiters.cc/downloads/desktop/models/x", &drifted, &ok);
        let error = error.unwrap();
        assert!(error.contains("https://orbiters.cc/downloads/desktop/models/x") && error.contains(&format!("pinned {size} bytes")), "{error}");
        // Missing, or not reachable at all: not released either.
        assert!(judge(&ASR_MODEL, "m", &Seen::Answered { status: 404, size: Some(9) }, &ok).0.is_some());
        assert!(judge(&ASR_MODEL, "m", &Seen::Unreachable("refused".into()), &ok).0.unwrap().contains("unreachable (refused)"));
    }
}
