//! The list a window shows of the other devices' pictures: written whole by the service (`tiles.bin`), read by the window
//! off its UI thread when the revision it is told moves. Sealed (review N01): under a key the service makes for its run and
//! gives the window with the revision (never written down), so the file says nothing once the run ended; the service
//! removes it when it stops.

use crate::remote::DeviceKey;
use crate::{fsx, Entry};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use rand_core::RngCore;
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

const AAD: &[u8] = b"orbiters-pictures 2026-12-01 tiles";

/// A new key for a run's list.
pub fn new_key() -> [u8; 32] {
    let mut k = [0u8; 32];
    rand_core::OsRng.fill_bytes(&mut k);
    k
}

pub fn write(file: &Path, key: &[u8; 32], tiles: Vec<TileOut>) -> std::io::Result<()> {
    let list = TilesFile { v: 1, tiles };
    let mut plain = postcard::to_stdvec(&list).map_err(std::io::Error::other)?;
    crate::wire::write_lengths(&mut plain, list.tiles.iter().map(|t| &t.entry));
    let mut nonce = [0u8; 24];
    rand_core::OsRng.fill_bytes(&mut nonce);
    let ct = XChaCha20Poly1305::new(key.into()).encrypt(XNonce::from_slice(&nonce), Payload { msg: &plain, aad: AAD }).map_err(|_| std::io::Error::other("seal"))?;
    let mut out = nonce.to_vec();
    out.extend_from_slice(&ct);
    fsx::write_atomic(file, &out)
}

/// The list in `file`; nothing when it is missing, of another key or version.
pub fn read(file: &Path, key: &[u8; 32]) -> Vec<TileOut> {
    let Ok(b) = std::fs::read(file) else { return Vec::new() };
    if b.len() < 40 {
        return Vec::new();
    }
    let Ok(plain) = XChaCha20Poly1305::new(key.into()).decrypt(XNonce::from_slice(&b[..24]), Payload { msg: &b[24..], aad: AAD }) else { return Vec::new() };
    let Ok((mut list, tail)) = postcard::take_from_bytes::<TilesFile>(&plain) else { return Vec::new() };
    if list.v != 1 || crate::wire::read_lengths(tail, list.tiles.iter_mut().map(|t| &mut t.entry)).is_none() {
        return Vec::new();
    }
    list.tiles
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
