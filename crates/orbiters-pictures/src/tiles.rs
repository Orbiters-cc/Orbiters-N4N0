//! The list a window shows of the other devices' pictures: written whole by the service (`tiles.bin`), read by the window
//! off its UI thread when the revision it is told moves.

use crate::remote::DeviceKey;
use crate::{fsx, Entry};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// One picture of the other devices, and the copy here when there is one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TileOut {
    pub entry: Entry,
    pub holders: Vec<DeviceKey>,
    pub here: Option<PathBuf>,
    pub kept: bool,
}

#[derive(Default, Serialize, Deserialize)]
struct TilesFile {
    v: u8,
    tiles: Vec<TileOut>,
}

pub fn write(file: &Path, tiles: Vec<TileOut>) -> std::io::Result<()> {
    fsx::write_atomic(file, &postcard::to_stdvec(&TilesFile { v: 1, tiles }).map_err(std::io::Error::other)?)
}

/// The list in `file`; nothing when it is missing or of another version.
pub fn read(file: &Path) -> Vec<TileOut> {
    std::fs::read(file).ok().and_then(|b| postcard::from_bytes::<TilesFile>(&b).ok()).filter(|t| t.v == 1).map(|t| t.tiles).unwrap_or_default()
}

/// Runs `fut` until it ends, or until `stop()` says so (looked at every 100 ms): `None` then. Dropping a blob's fetch keeps
/// what arrived in its partial file for the next try.
pub async fn until<T>(stop: &(dyn Fn() -> bool + Sync), fut: impl std::future::Future<Output = T>) -> Option<T> {
    tokio::pin!(fut);
    loop {
        tokio::select! {
            r = &mut fut => return Some(r),
            () = tokio::time::sleep(std::time::Duration::from_millis(100)) => {
                if stop() {
                    return None;
                }
            }
        }
    }
}
