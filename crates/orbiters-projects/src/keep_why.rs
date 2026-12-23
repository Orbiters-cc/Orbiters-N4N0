//! Why a project's updates could not be installed by themselves ([`crate::keep`]), in the person's words. vrc-get passes on the words of
//! the error under it alone (`io::Error`s made of a text), so what it was is read from the whole chain: the system's codes, which are
//! the same in every language, and the words of the HTTP client this app is built with.
use orbiters_i18n::tr;
use serde::{Deserialize, Serialize};

/// What stopped it, kept in the journal without its words: they are said in the language of the moment.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Why {
    NoConnection { site: Option<String> },
    NoAnswer { site: Option<String> },
    /// The site answered, and not with the package.
    Refused { site: Option<String>, status: u16 },
    NoSpace,
    InUse,
    Denied,
    /// Not the archive its repository announced.
    Damaged,
}

impl Why {
    pub fn of(e: &anyhow::Error) -> Option<Self> {
        Self::read(&format!("{e:#}"))
    }

    fn read(text: &str) -> Option<Self> {
        let words = text.to_ascii_lowercase();
        let has = |any: &[&str]| any.iter().any(|w| words.contains(w));
        let code = |any: &[u32]| any.iter().any(|c| words.contains(&format!("os error {c})")));
        let (space, used, denied, unreachable): (&[u32], &[u32], &[u32], &[u32]) = if cfg!(windows) {
            (&[112, 39], &[32, 33], &[5], &[10050, 10051, 10065])
        } else if cfg!(target_os = "macos") {
            (&[28, 69], &[16], &[13, 1], &[50, 51, 65])
        } else {
            (&[28, 122], &[16], &[13, 1], &[100, 101, 113])
        };
        let site = || site(text);
        if code(space) {
            return Some(Self::NoSpace);
        }
        if let Some((_, rest)) = words.split_once("http status ").and_then(|(_, r)| r.split_once('(')) {
            let status = rest.split(|c: char| !c.is_ascii_digit()).next().and_then(|n| n.parse().ok())?;
            return Some(Self::Refused { site: site(), status });
        }
        if has(&["dns error"]) || code(unreachable) { // i18n: not shown (words of the error)
            return Some(Self::NoConnection { site: site() });
        }
        if has(&["client error (connect)", "error sending request", "timed out", "request or response body error", "error decoding response body"]) { // i18n: not shown (words of the error)
            return Some(Self::NoAnswer { site: site() });
        }
        if code(used) {
            return Some(Self::InUse);
        }
        if code(denied) {
            return Some(Self::Denied);
        }
        has(&["unexpected sha256 hash"]).then_some(Self::Damaged) // i18n: not shown (words of the error)
    }

    /// Whether it may be gone soon by itself.
    pub fn passes(&self) -> bool {
        match self {
            Self::NoConnection { .. } | Self::NoAnswer { .. } | Self::InUse => true,
            Self::Refused { status, .. } => *status == 429 || *status >= 500,
            Self::NoSpace | Self::Denied | Self::Damaged => false,
        }
    }

    /// One sentence.
    pub fn words(&self) -> String {
        let named = |site: &Option<String>| site.clone().unwrap_or_else(|| tr("The package's site").to_string());
        match self {
            Self::NoConnection { site: Some(site) } => tr!("There was no internet connection, or {site} could not be found.", site = site),
            Self::NoConnection { site: None } => tr("There was no internet connection.").into(),
            Self::NoAnswer { site } => tr!("{site} did not answer.", site = named(site)),
            Self::Refused { site, status: 404 | 410 } => tr!("{site} no longer has the download.", site = named(site)),
            Self::Refused { site, status } => tr!("{site} refused the download (error {status}).", site = named(site), status = status),
            Self::NoSpace => tr("There is not enough free space on the disk.").into(),
            Self::InUse => tr("A file it needs is in use by another program.").into(),
            // Windows says the same of a folder in which another program has a file open.
            Self::Denied => tr("A file of the project could not be changed: another program uses it, or this computer does not allow it.").into(),
            Self::Damaged => tr("The download is not the one its repository announced.").into(),
        }
    }
}

/// The host of the address an HTTP error names (`… for url (https://host/…)`).
fn site(text: &str) -> Option<String> {
    let from = text.find("url (")? + 5;
    let address = text[from..].split(')').next()?;
    url::Url::parse(address).ok()?.host_str().map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_stopped_it_is_read_from_the_error_under_it() {
        let github = || Some("github.com".to_string());
        let under = "Nothing was changed: error sending request for url (https://github.com/a/b.zip): client error (Connect): ";
        assert_eq!(Why::read(&format!("{under}dns error: No such host is known. (os error 11001)")), Some(Why::NoConnection { site: github() }));
        assert_eq!(Why::read(&format!("{under}tcp connect error: Connection timed out")), Some(Why::NoAnswer { site: github() }));
        assert_eq!(Why::read("x: HTTP status server error (503 Service Unavailable) for url (https://github.com/a)"), Some(Why::Refused { site: github(), status: 503 }));
        assert_eq!(Why::read("x: request or response body error: operation timed out"), Some(Why::NoAnswer { site: None }));
        assert_eq!(Why::read("x: Downloaded file for a@1 has an unexpected SHA256 hash. This may be"), Some(Why::Damaged));
        assert_eq!(Why::read("These package changes conflict with installed packages: a."), None, "its own words then");
        #[cfg(windows)]
        for (code, why) in [(112, Why::NoSpace), (32, Why::InUse), (5, Why::Denied)] {
            // In any language of Windows: the code alone counts.
            assert_eq!(Why::read(&format!("Nothing was changed: {}", std::io::Error::from_raw_os_error(code))), Some(why));
        }
    }

    #[test]
    fn a_failure_that_passes_is_tried_again_sooner() {
        assert!(Why::NoConnection { site: None }.passes() && Why::InUse.passes() && Why::Refused { site: None, status: 503 }.passes());
        assert!(!Why::NoSpace.passes() && !Why::Refused { site: None, status: 404 }.passes());
        assert_eq!(Why::NoAnswer { site: None }.words(), "The package's site did not answer.");
    }
}
