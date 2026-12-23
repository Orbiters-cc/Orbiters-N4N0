//! One nonblocking cross-process lock per project. Package plans may span
//! awaits, so ownership follows an open handle, not a thread or a runtime.
use std::{fs::File, io, path::Path};

#[cfg(unix)]
pub fn acquire(project: &Path) -> io::Result<File> {
    let f = File::open(project)?;
    f.try_lock().map_err(io::Error::from)?;
    Ok(f)
}

#[cfg(windows)]
pub fn acquire(project: &Path) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows::Win32::Storage::FileSystem::{FILE_FLAG_DELETE_ON_CLOSE, FILE_FLAG_OPEN_REPARSE_POINT};
    let id = crate::owned::id_of(project)?;
    let path = std::env::temp_dir().join(format!("orbiters-packages-{}-{}.lock", id.volume, id.index));
    File::options().write(true).create(true).truncate(false).share_mode(0).custom_flags((FILE_FLAG_DELETE_ON_CLOSE | FILE_FLAG_OPEN_REPARSE_POINT).0).open(path)
}

/// The automatic updater stores per-project exceptions keyed by discovery
/// path, plus the default for visible projects. Manual updates ignore this.
pub fn keeps(project: &Path, shown: bool) -> bool {
    let path = crate::data_dir().join("kept-projects.json");
    let Some(choices) = crate::own::read::<serde_json::Value>(&path) else { return false };
    choices["projects"].get(crate::discovery::key(project)).and_then(|v| v.as_bool()).unwrap_or_else(|| shown && choices["all"].as_bool() == Some(true))
}

/// The automatic keeper election never decides whether a manual plan may
/// run. Wait for a competing scan using the package request's own deadline.
pub(crate) async fn for_change(project: &Path, request: &crate::starting::Request) -> anyhow::Result<File> {
    loop {
        request.go_on(crate::starting::Waiting::ForUnity)?;
        match acquire(project) {
            Ok(held) => return Ok(held),
            Err(e)
                if std::time::Instant::now() < request.deadline
                    && (matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::AlreadyExists)
                        || cfg!(windows) && matches!(e.raw_os_error(), Some(32 | 33))) =>
            {
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
            Err(e) => return Err(e.into()),
        }
    }
}
