//! The Windows build of an avatar the signed-in account uploaded, for N4N0's instant studio: what VRChat says of the
//! avatar (`/avatars/{id}`), its newest standard Windows file, then that file. VRChat answers the file's address
//! (`/file/{id}/{version}/file`, with the session) by sending it elsewhere; that address is read without the session's
//! cookie and without the client's lock ([`BuildDownload`]), so a large file holds up no other request.
use super::*;

/// The largest avatar file read (VRChat's own limit for a Windows avatar download is 200 MB).
pub const BUILD_MAX: u64 = 400 * 1024 * 1024;

/// Which file an own avatar's Windows build is.
#[derive(Clone, Debug, PartialEq)]
pub struct OwnBuild {
    pub avatar: String,
    pub file: String,
    pub version: u64,
    /// The Unity version VRChat says it was built with.
    pub unity_version: String,
    /// When it was uploaded, as VRChat says it.
    pub uploaded: String,
    pub(super) at: BuildAt,
}
#[derive(Clone, Debug, PartialEq)]
pub(super) enum BuildAt {
    /// VRChat sent the file itself (a small one).
    Here(Vec<u8>),
    /// VRChat sent it to this address, read without the session.
    There(String),
}

/// The newest standard Windows build among an avatar's builds.
pub fn windows_build(packages: &[UnityPackage]) -> Option<&UnityPackage> {
    packages
        .iter()
        .filter(|p| p.platform == "standalonewindows" && p.variant.as_deref().is_none_or(|v| v == "standard") && p.file().is_some())
        .max_by_key(|p| p.asset_version)
}

/// The hosts a build may come from: VRChat's own file service and its storage.
fn build_url_allowed(url: &str) -> bool {
    let Ok(uri) = url.parse::<ureq::http::Uri>() else { return false };
    uri.scheme_str() == Some("https") && matches!(uri.host(), Some("api.vrchat.cloud" | "files.vrchat.cloud" | "assets.vrchat.com"))
}

impl Client {
    /// Which file the Windows build of the account's own avatar `id` is, and where it is read. Another account's
    /// avatar is [`Error::NotYours`]; an avatar with no Windows build is [`Error::NotFound`].
    pub fn own_avatar_build(&mut self, id: &str) -> Result<OwnBuild> {
        self.authenticated()?;
        let me = self.signed_in_user_id().map(str::to_owned).ok_or(Error::Unauthorized)?;
        let avatar = self.avatar_now(id)?;
        if avatar.author_id != me {
            return Err(Error::NotYours);
        }
        let package = windows_build(&avatar.unity_packages).ok_or(Error::NotFound)?.clone();
        let (file, version) = package.file().ok_or(Error::NotFound)?;
        let mut url = format!("{BASE}/file/{}/{version}/file", encode(&file));
        for _ in 0..5 {
            let r = self.request("files", "GET", std::mem::take(&mut url), None, None)?;
            let at = if (200..300).contains(&r.status) {
                Some(BuildAt::Here(r.body))
            } else {
                let next = r.location.ok_or(Error::InvalidResponse)?;
                if !build_url_allowed(&next) {
                    return Err(Error::UnsafeUrl);
                }
                // VRChat's API sends on with the session; its storage is read without it.
                if next.starts_with("https://api.vrchat.cloud/") {
                    url = next;
                    None
                } else {
                    Some(BuildAt::There(next))
                }
            };
            if let Some(at) = at {
                return Ok(OwnBuild { avatar: id.into(), file, version, unity_version: package.unity_version, uploaded: package.created_at.unwrap_or_default(), at });
            }
        }
        Err(Error::InvalidResponse)
    }
    /// What reads a build found by [`Self::own_avatar_build`], held apart from the client (no lock, no cookie).
    pub fn build_download(&self) -> BuildDownload {
        BuildDownload { transport: self.transport.clone() }
    }
}

/// Reads an own avatar's build into a file, apart from the client.
pub struct BuildDownload {
    transport: Arc<dyn Transport>,
}
impl BuildDownload {
    /// Writes `build` into `to`, at most [`BUILD_MAX`] bytes; `progress(read, total)` is told as it goes and stops the
    /// download when it answers false. Gives the bytes written.
    pub fn write(&self, build: &OwnBuild, to: &mut dyn std::io::Write, progress: &mut dyn FnMut(u64, Option<u64>) -> bool) -> Result<u64> {
        match &build.at {
            BuildAt::Here(bytes) => {
                to.write_all(bytes).map_err(|_| Error::Storage)?;
                progress(bytes.len() as u64, Some(bytes.len() as u64));
                Ok(bytes.len() as u64)
            }
            BuildAt::There(url) => {
                if !build_url_allowed(url) {
                    return Err(Error::UnsafeUrl);
                }
                self.transport.download(url, to, BUILD_MAX, progress)
            }
        }
    }
}

/// [`Transport::download`] over a real connection: no cookie, no redirect, a body read as it comes.
pub(super) fn http_download(agent: &ureq::Agent, url: &str, to: &mut dyn std::io::Write, max: u64, progress: &mut dyn FnMut(u64, Option<u64>) -> bool) -> Result<u64> {
    use std::io::Read as _;
    let response = agent.get(url).config().timeout_global(Some(Duration::from_secs(30 * 60))).build().call().map_err(|_| Error::Unavailable)?;
    match response.status().as_u16() {
        200 => {}
        403 | 404 => return Err(Error::NotFound),
        429 => return Err(Error::RateLimited(Duration::from_secs(60))),
        _ => return Err(Error::Unavailable),
    }
    let total = response.headers().get("content-length").and_then(|h| h.to_str().ok()).and_then(|s| s.parse::<u64>().ok());
    if total.is_some_and(|t| t > max) {
        return Err(Error::InvalidResponse);
    }
    let mut body = response.into_body();
    let mut reader = body.with_config().limit(max).reader();
    let mut buffer = vec![0u8; 256 * 1024];
    let mut read = 0u64;
    loop {
        let n = reader.read(&mut buffer).map_err(|_| Error::Unavailable)?;
        if n == 0 {
            break;
        }
        to.write_all(&buffer[..n]).map_err(|_| Error::Storage)?;
        read += n as u64;
        if !progress(read, total) {
            return Err(Error::Disabled);
        }
    }
    if total.is_some_and(|t| t != read) {
        return Err(Error::Unavailable);
    }
    Ok(read)
}

#[cfg(test)]
mod tests {
    use super::super::tests::*;
    use super::*;

    fn avatar(author: &str, packages: serde_json::Value) -> String {
        serde_json::json!({"id": "avtr_mine", "name": "Mine", "authorId": author, "unityPackages": packages}).to_string()
    }
    fn package(platform: &str, file: &str, version: u64, variant: Option<&str>) -> serde_json::Value {
        serde_json::json!({
            "platform": platform, "assetVersion": version, "unityVersion": "2022.3.22f1", "variant": variant,
            "assetUrl": format!("https://api.vrchat.cloud/api/1/file/{file}/{version}/file"), "created_at": "2026-12-01T10:00:00Z",
        })
    }
    fn redirect(to: &str) -> Response {
        let mut r = response(302, "", &[]);
        r.location = Some(to.into());
        r
    }

    #[test]
    fn the_newest_standard_windows_build_is_chosen() {
        let packages: Vec<UnityPackage> = serde_json::from_value(serde_json::json!([
            package("standalonewindows", "file_a", 3, None),
            package("standalonewindows", "file_b", 5, Some("standard")),
            package("standalonewindows", "file_c", 9, Some("impostor")),
            package("android", "file_d", 12, None),
        ]))
        .unwrap();
        assert_eq!(windows_build(&packages).unwrap().file(), Some(("file_b".into(), 5)));
        assert!(windows_build(&packages[3..]).is_none(), "a Quest-only avatar has no build here");
    }

    #[test]
    fn an_own_avatar_build_is_found_and_read_without_the_session() {
        let (mut c, seen) = mock_signed_in(vec![
            response(200, &avatar("usr_me", serde_json::json!([package("standalonewindows", "file_x", 4, None)])), &[]),
            redirect("https://files.vrchat.cloud/avatars/x.vrca?sig=1"),
        ]);
        c.cookies.auth = "secret".into();
        c.user = Some(User { id: "usr_me".into(), ..Default::default() });
        let build = c.own_avatar_build("avtr_mine").unwrap();
        assert_eq!((build.file.as_str(), build.version, build.unity_version.as_str()), ("file_x", 4, "2022.3.22f1"));
        assert_eq!(build.at, BuildAt::There("https://files.vrchat.cloud/avatars/x.vrca?sig=1".into()));
        let asked: Vec<String> = seen.lock().unwrap().iter().map(|r| r.url.clone()).collect();
        assert_eq!(asked, ["https://api.vrchat.cloud/api/1/avatars/avtr_mine", "https://api.vrchat.cloud/api/1/file/file_x/4/file"]);
    }

    #[test]
    fn another_accounts_avatar_and_foreign_hosts_are_refused() {
        let (mut c, seen) = mock_signed_in(vec![response(200, &avatar("usr_other", serde_json::json!([package("standalonewindows", "file_x", 4, None)])), &[])]);
        c.cookies.auth = "secret".into();
        c.user = Some(User { id: "usr_me".into(), ..Default::default() });
        assert_eq!(c.own_avatar_build("avtr_mine"), Err(Error::NotYours));
        assert_eq!(seen.lock().unwrap().len(), 1, "nothing of the file is asked");

        let (mut c, _) = mock_signed_in(vec![
            response(200, &avatar("usr_me", serde_json::json!([package("standalonewindows", "file_x", 4, None)])), &[]),
            redirect("https://elsewhere.example/x.vrca"),
        ]);
        c.cookies.auth = "secret".into();
        c.user = Some(User { id: "usr_me".into(), ..Default::default() });
        assert_eq!(c.own_avatar_build("avtr_mine"), Err(Error::UnsafeUrl));

        let (mut c, _) = mock_signed_in(vec![response(200, &avatar("usr_me", serde_json::json!([package("android", "file_q", 4, None)])), &[])]);
        c.cookies.auth = "secret".into();
        c.user = Some(User { id: "usr_me".into(), ..Default::default() });
        assert_eq!(c.own_avatar_build("avtr_mine"), Err(Error::NotFound), "a Quest-only avatar");
    }

    /// Against a loopback fake of VRChat's API and storage: the file is streamed into place, its storage is asked
    /// without the session's cookie, and the progress can stop it.
    #[test]
    fn a_build_is_streamed_from_the_fake_storage_without_the_cookie() {
        use std::io::{Read as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let bundle: Vec<u8> = (0..3_000_000u32).map(|i| (i % 251) as u8).collect();
        let served = bundle.clone();
        let requests = Arc::new(Mutex::new(Vec::<String>::new()));
        let heard = requests.clone();
        let server = std::thread::spawn(move || {
            for _ in 0..3 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut head = Vec::new();
                let mut byte = [0u8; 1];
                while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap() == 1 {
                    head.push(byte[0]);
                }
                let head = String::from_utf8_lossy(&head).to_string();
                heard.lock().unwrap().push(head.clone());
                let path = head.split_whitespace().nth(1).unwrap_or("").to_string();
                if path.starts_with("/avatars/") {
                    let body = avatar("usr_me", serde_json::json!([package("standalonewindows", "file_x", 4, None)]));
                    write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
                } else if path.starts_with("/file/") {
                    write!(stream, "HTTP/1.1 302 Found\r\nLocation: https://files.vrchat.cloud/store/x.vrca?sig=1\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
                } else {
                    write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", served.len()).unwrap();
                    let _ = stream.write_all(&served);
                }
            }
        });
        let mut c = loopback_client_inner(Arc::new(Gate::for_duration(Duration::from_secs(3600))), base, None);
        c.cookies.auth = "secret-cookie".into();
        c.user = Some(User { id: "usr_me".into(), ..Default::default() });
        let build = c.own_avatar_build("avtr_mine").unwrap();
        let download = c.build_download();
        drop(c);
        let mut out = Vec::new();
        let mut steps = 0;
        let written = download.write(&build, &mut out, &mut |_, total| {
            steps += 1;
            assert_eq!(total, Some(3_000_000));
            true
        });
        server.join().unwrap();
        assert_eq!(written, Ok(3_000_000));
        assert!(out == bundle && steps > 1);
        let heard = requests.lock().unwrap();
        assert!(heard[0].contains("secret-cookie") && heard[1].contains("secret-cookie"), "the API is asked with the session");
        assert!(heard[2].starts_with("GET /store/x.vrca?sig=1") && !heard[2].contains("secret-cookie"), "the storage is not: {}", heard[2]);
    }
}
