//! Asking Orbiters for the add-on: the manifest route, and a package's files, with the account's credential in the header, no
//! redirect followed and nothing cached. What an answer is worth is decided elsewhere (`orbiters_addon::package`).

use orbiters_addon::package::decide::Answer;
use orbiters_addon::package::documents::{File as Named, Platform};
use orbiters_addon::package::files::{Head, Incoming, NotIt};
use orbiters_core::account::Api;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::time::Duration;

/// The manifest route's answer at most.
const ANSWER_BYTES: u64 = 1 << 20;
/// How long it may take.
const ANSWER_WITHIN: Duration = Duration::from_secs(20);
/// How often a file is gone on with where it was cut, before it is begun anew once, and given up.
const PARTS: u32 = 8;
/// How long the server may ask to wait, at most, before a try counts as failed.
const WAIT_MOST: Duration = Duration::from_secs(60);

/// The account a request is made as.
#[derive(Clone)]
pub struct Account {
    pub api: Api,
    pub token: String,
}

fn get(account: &Account, path: &str, within: Option<Duration>) -> ureq::RequestBuilder<ureq::typestate::WithoutBody> {
    let request = account.api.agent().get(&account.api.url(path));
    let config = request.config().max_redirects(0).max_redirects_will_error(false).http_status_as_error(false);
    let request = match within {
        Some(within) => config.timeout_global(Some(within)).build(),
        None => config.timeout_global(Some(orbiters_core::account::TRANSFER_TIMEOUT)).timeout_recv_response(Some(orbiters_core::account::TRANSFER_ANSWER)).build(),
    };
    request.header("Authorization", &format!("Bearer {}", account.token)).header("Accept-Encoding", "identity").header("Cache-Control", "no-store")
}

/// What the manifest route answers; `None` when it cannot be reached.
pub fn ask(account: &Account, platform: Platform, protocol: u32) -> Option<Answer> {
    let response = get(account, &format!("n4n0/bridge-addon/manifest?platform={}&protocol={protocol}", platform.name()), Some(ANSWER_WITHIN)).call().ok()?;
    let status = response.status().as_u16();
    let mut body = Vec::new();
    response.into_body().into_reader().take(ANSWER_BYTES + 1).read_to_end(&mut body).ok()?;
    let body = (body.len() as u64 <= ANSWER_BYTES).then(|| serde_json::from_slice(&body).ok()).flatten();
    Some(Answer { status, body })
}

/// Why a file was not fetched.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotFetched {
    /// Not for this account, not any more: nothing of it is gone on with.
    Gone,
    /// It did not come, or what came is not it.
    Failed,
    /// Called off.
    Cancelled,
    /// It cannot be written here.
    Unwritable,
}

/// One answer to a request for the file from `from` on.
pub struct Part {
    pub head: Head,
    pub retry_after: Option<u64>,
    pub body: Box<dyn Read + Send>,
}

/// Fetches `file` into `to` (a new one), in as many parts as it takes. `ask(from)` asks for it from there on; `came` hears how much
/// more there is, and says whether to go on; `wait` waits that long.
pub fn file(file: &Named, to: &Path, ask: &dyn Fn(u64) -> Option<Part>, came: &dyn Fn(u64) -> bool, wait: &dyn Fn(Duration)) -> Result<(), NotFetched> {
    let mut out = std::fs::OpenOptions::new().write(true).create_new(true).open(to).map_err(|_| NotFetched::Unwritable)?;
    let mut incoming = Incoming::new(file);
    let mut anew = false;
    for _ in 0..PARTS {
        if !came(0) {
            return Err(NotFetched::Cancelled);
        }
        let from = incoming.have();
        let Some(mut part) = ask(from) else {
            wait(Duration::from_secs(1));
            continue;
        };
        match part.head.status {
            401 | 403 | 404 => return Err(NotFetched::Gone),
            429 | 503 => {
                wait(Duration::from_secs(part.retry_after.unwrap_or(5)).min(WAIT_MOST));
                continue;
            }
            _ => {}
        }
        let came_to = incoming.begins(from, &part.head).and_then(|()| {
            let fresh = incoming.have() == 0;
            take(&mut part.body, &mut incoming, &mut out, fresh, came)
        });
        match came_to {
            Ok(Some(())) => {}
            Ok(None) => return Err(NotFetched::Cancelled),
            // (the disk, not the server)
            Err(NotIt::NotTheFile) if part.head.status == 200 => return Err(NotFetched::Unwritable),
            Err(_) if anew => return Err(NotFetched::Failed),
            Err(_) => {
                // Thrown away, and begun anew, once.
                anew = true;
                incoming = Incoming::new(file);
                out.set_len(0).and_then(|()| out.seek(SeekFrom::Start(0))).map_err(|_| NotFetched::Unwritable)?;
                continue;
            }
        }
        match incoming.whole() {
            Ok(()) => return out.sync_all().map_err(|_| NotFetched::Unwritable),
            Err(NotIt::Incomplete) => wait(Duration::from_millis(200)),
            Err(_) if anew => return Err(NotFetched::Failed),
            Err(_) => {
                anew = true;
                incoming = Incoming::new(file);
                out.set_len(0).and_then(|()| out.seek(SeekFrom::Start(0))).map_err(|_| NotFetched::Unwritable)?;
            }
        }
    }
    Err(NotFetched::Failed)
}

/// Reads a part to its end, or until the line is cut (what came until then counts). `Ok(None)`: called off.
fn take(body: &mut dyn Read, incoming: &mut Incoming<'_>, out: &mut std::fs::File, fresh: bool, came: &dyn Fn(u64) -> bool) -> Result<Option<()>, NotIt> {
    if fresh {
        out.set_len(0).and_then(|()| out.seek(SeekFrom::Start(0))).map_err(|_| NotIt::NotTheFile)?;
    }
    let mut chunk = vec![0u8; 1 << 16];
    loop {
        let n = match body.read(&mut chunk) {
            Ok(0) | Err(_) => return Ok(Some(())),
            Ok(n) => n,
        };
        incoming.bytes(&chunk[..n])?;
        out.write_all(&chunk[..n]).map_err(|_| NotIt::NotTheFile)?;
        if !came(n as u64) {
            return Ok(None);
        }
    }
}

/// A file of a package's, asked of Orbiters.
pub fn part(account: &Account, file: &Named, from: u64) -> Option<Part> {
    let mut request = get(account, &format!("n4n0/bridge-addon/files/{}", file.sha256), None);
    if from > 0 {
        request = request.header("Range", &format!("bytes={from}-")).header("If-Range", &format!("\"{}\"", file.sha256));
    }
    let response = request.call().ok()?;
    let text = |name: &str| response.headers().get(name).and_then(|v| v.to_str().ok()).map(str::to_string);
    let head = Head { status: response.status().as_u16(), content_range: text("content-range"), encoded: text("content-encoding").is_some_and(|e| !e.eq_ignore_ascii_case("identity")) };
    let retry_after = text("retry-after").and_then(|t| t.trim().parse().ok());
    Some(Part { head, retry_after, body: Box::new(response.into_body().into_with_config().limit(file.size + 1).reader()) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_addon::package::documents::{sha256_hex, Role};
    use std::cell::{Cell, RefCell};

    fn named(bytes: &[u8]) -> Named {
        Named { name: "program".into(), role: Role::Program, size: bytes.len() as u64, sha256: sha256_hex(bytes) }
    }

    /// Fetches `bytes` from answers given one after the other: what came of it, where each was asked from, and how long was waited.
    fn fetched(bytes: &[u8], answers: Vec<Option<(u16, Option<&str>, Option<u64>, &[u8])>>, most: u64) -> (Result<Vec<u8>, NotFetched>, Vec<u64>, u64) {
        let dir = std::env::temp_dir().join(format!("orbiters-addon-fetch-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let to = dir.join("file");
        let answers = RefCell::new(answers.into_iter());
        let (asked, waited, came) = (RefCell::new(Vec::new()), Cell::new(0), Cell::new(0));
        let got = file(
            &named(bytes),
            &to,
            &|from| {
                asked.borrow_mut().push(from);
                let (status, range, retry_after, body) = answers.borrow_mut().next().flatten()?;
                Some(Part { head: Head { status, content_range: range.map(str::to_string), encoded: false }, retry_after, body: Box::new(std::io::Cursor::new(body.to_vec())) })
            },
            &|n| {
                came.set(came.get() + n);
                came.get() <= most
            },
            &|long| waited.set(waited.get() + long.as_secs()),
        );
        let got = got.map(|()| std::fs::read(&to).unwrap());
        std::fs::remove_dir_all(dir).unwrap();
        (got, asked.into_inner(), waited.get())
    }

    #[test]
    fn a_file_comes_whole_or_in_parts_and_is_what_was_signed() {
        let b = b"the program itself".as_slice();
        assert_eq!(fetched(b, vec![Some((200, None, None, b))], u64::MAX), (Ok(b.to_vec()), vec![0], 0));
        // Cut, and gone on with where it was.
        assert_eq!(fetched(b, vec![Some((200, None, None, &b[..5])), Some((206, Some("bytes 5-17/18"), None, &b[5..9])), None, Some((206, Some("bytes 9-17/18"), None, &b[9..]))], u64::MAX).0, Ok(b.to_vec()));
        // Another part than the one asked for, the whole file in its place, other bytes, or too many: thrown away, begun anew, once.
        for (status, range, body) in [(206, Some("bytes 4-17/18"), &b[4..]), (200, None, b), (206, Some("bytes 5-17/18"), b"other bytes!!"), (206, Some("bytes 5-17/18"), b"and more than there is"), (416, Some("bytes */18"), b"")] {
            let (got, asked, _) = fetched(b, vec![Some((200, None, None, &b[..5])), Some((status, range, None, body)), Some((200, None, None, b))], u64::MAX);
            assert_eq!((got, asked), (Ok(b.to_vec()), vec![0, 5, 0]), "{status} {range:?}");
            let again = vec![Some((200, None, None, &b[..5])), Some((status, range, None, body)), Some((200, None, None, &b[..5])), Some((status, range, None, body))];
            assert_eq!(fetched(b, again, u64::MAX).0, Err(NotFetched::Failed), "{status} {range:?}, twice");
        }
        // Not for this account (any more); busy: as long as the server says.
        assert_eq!(fetched(b, vec![Some((200, None, None, &b[..5])), Some((404, None, None, b""))], u64::MAX).0, Err(NotFetched::Gone));
        assert_eq!(fetched(b, vec![Some((429, None, Some(7), b"")), Some((503, None, None, b"")), Some((200, None, None, b))], u64::MAX), (Ok(b.to_vec()), vec![0, 0, 0], 12));
        assert_eq!(fetched(b, vec![Some((302, None, None, b"")), Some((302, None, None, b""))], u64::MAX).0, Err(NotFetched::Failed), "a redirect is no file");
        // Called off before its next write; never there.
        assert_eq!(fetched(b, vec![Some((200, None, None, b))], 10).0, Err(NotFetched::Cancelled));
        assert_eq!(fetched(b, vec![None, None, None], u64::MAX).0, Err(NotFetched::Failed));
    }
}
