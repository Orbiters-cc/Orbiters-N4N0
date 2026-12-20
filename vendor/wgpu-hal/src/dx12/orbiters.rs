//! Orbiters - N4N0 (batch 1230, see ORBITERS.md): two things a process may ask of the DX12 backend before it makes an
//! instance, for the window's start.
//!
//! - [`expose_only_once`]: the next listing of adapters exposes only those a filter keeps. Exposing an adapter makes a D3D12
//!   device on its GPU to read what it can do: the window, which draws on one GPU, made one on every GPU of the computer.
//!   When the filter keeps none, every adapter is exposed as before.
//! - [`keep_compiled_shaders`]: what FXC compiles is kept in a folder and read back the next time the same source is
//!   compiled the same way (the key is the HLSL text, its entry point, its target and the compile flags). FXC took about
//!   200 ms of every window start for the same shaders.

use alloc::{boxed::Box, string::String, vec::Vec};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

/// What DXGI says of an adapter before anything is made on it.
#[derive(Clone, Debug)]
pub struct AdapterDesc {
    pub vendor: u32,
    pub device: u32,
    pub sub_sys: u32,
    pub revision: u32,
    /// DXGI_ADAPTER_FLAG_SOFTWARE (WARP).
    pub software: bool,
    pub name: String,
}

type Filter = Box<dyn Fn(&AdapterDesc) -> bool + Send + Sync>;

static FILTER: Mutex<Option<Filter>> = Mutex::new(None);

/// The next DX12 listing of adapters (one only: it takes the filter) exposes only those `keep` keeps, or all when it keeps
/// none.
pub fn expose_only_once(keep: impl Fn(&AdapterDesc) -> bool + Send + Sync + 'static) {
    *FILTER.lock().unwrap_or_else(|p| p.into_inner()) = Some(Box::new(keep));
}

pub(super) fn take_filter() -> Option<Filter> {
    FILTER.lock().unwrap_or_else(|p| p.into_inner()).take()
}

static SHADERS: OnceLock<PathBuf> = OnceLock::new();

/// From now on, what FXC compiles in this process is kept in `dir` and read back from it (the first call decides).
pub fn keep_compiled_shaders(dir: PathBuf) {
    let _ = SHADERS.set(dir);
}

/// FNV-1a over `parts`, with each part's length: two of them, seeded apart, make the 128-bit key.
fn key(parts: &[&[u8]]) -> String {
    let fnv = |mut h: u64| {
        for p in parts {
            for b in (p.len() as u64).to_le_bytes().iter().chain(p.iter()) {
                h ^= u64::from(*b);
                h = h.wrapping_mul(0x0000_0100_0000_01b3);
            }
        }
        h
    };
    alloc::format!("{:016x}{:016x}", fnv(0xcbf2_9ce4_8422_2325), fnv(0x6c62_272e_07bb_0142))
}

/// Whether `bytes` is a whole DXBC container (its magic and the size its header says).
fn whole(bytes: &[u8]) -> bool {
    bytes.len() > 32 && &bytes[..4] == b"DXBC" && u32::from_le_bytes([bytes[24], bytes[25], bytes[26], bytes[27]]) as usize == bytes.len()
}

/// The file `parts` are kept in, when shaders are kept.
pub(super) fn shader_file(parts: &[&[u8]]) -> Option<PathBuf> {
    Some(SHADERS.get()?.join(alloc::format!("{}.dxbc", key(parts))))
}

/// What was kept in `file`, if it is whole.
pub(super) fn kept_shader(file: &std::path::Path) -> Option<Vec<u8>> {
    let bytes = std::fs::read(file).ok()?;
    whole(&bytes).then_some(bytes)
}

/// Keeps `bytes` in `file` (written beside it, then renamed: a reader never sees half of one). The folder keeps the 256
/// files used last.
pub(super) fn keep_shader(file: &std::path::Path, bytes: &[u8]) {
    if !whole(bytes) {
        return;
    }
    let Some(dir) = file.parent() else { return };
    let _ = std::fs::create_dir_all(dir);
    let temp = file.with_extension(alloc::format!("{}.tmp", std::process::id()));
    if std::fs::write(&temp, bytes).is_err() || std::fs::rename(&temp, file).is_err() {
        let _ = std::fs::remove_file(&temp);
        return;
    }
    let mut files: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "dxbc"))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    if files.len() > 256 {
        files.sort();
        for (_, old) in &files[..files.len() - 256] {
            let _ = std::fs::remove_file(old);
        }
    }
}

/// A kept shader read back is marked used (its time), so that the folder keeps what is in use.
pub(super) fn touch(file: &std::path::Path) {
    if let Ok(f) = std::fs::File::options().write(true).open(file) {
        let _ = f.set_modified(std::time::SystemTime::now());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_differ_by_every_part_and_by_where_parts_split() {
        let a = key(&[b"float4 main()", b"vs_main", b"vs_5_1", &1u32.to_le_bytes()]);
        assert_eq!(a, key(&[b"float4 main()", b"vs_main", b"vs_5_1", &1u32.to_le_bytes()]));
        assert_ne!(a, key(&[b"float4 main()", b"vs_main", b"vs_5_1", &0u32.to_le_bytes()]));
        assert_ne!(a, key(&[b"float4 main()", b"fs_main", b"vs_5_1", &1u32.to_le_bytes()]));
        assert_ne!(key(&[b"ab", b"c"]), key(&[b"a", b"bc"]));
        assert_eq!(a.len(), 32);
    }

    #[test]
    fn only_a_whole_container_is_kept_or_read() {
        let mut dxbc = vec![0u8; 64];
        dxbc[..4].copy_from_slice(b"DXBC");
        dxbc[24..28].copy_from_slice(&64u32.to_le_bytes());
        assert!(whole(&dxbc));
        assert!(!whole(&dxbc[..63]), "cut short");
        let mut other = dxbc.clone();
        other[0] = b'X';
        assert!(!whole(&other));
    }
}
