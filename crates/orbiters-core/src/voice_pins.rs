//! The speech models Orbiters downloads, pinned: where its own copy is, where they were published, and the bytes they must
//! be. Nothing here depends on anything but serde: `cargo xtask` includes this very file to check the copies before a release.

use serde::{Deserialize, Serialize};

/// Where the models came from first: k2-fsa's releases of sherpa-onnx models (Silero VAD: MIT; Parakeet TDT 0.6B v3:
/// CC-BY-4.0, NVIDIA). A release asset there can be replaced (Parakeet's was, on 2026-11-07: every install refused it for five
/// weeks), so Orbiters serves its own copy of exactly the pinned bytes ([`MIRROR`]) and tries there first; these addresses are
/// the fallback, taken only when what they send is the same pinned file.
pub const VAD_URL: &str = "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/silero_vad_v5.onnx";
pub const ASR_URL: &str = "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8.tar.bz2";

/// Orbiters' own copy of the models: the `models` folder of the update feed (`{feed}/models`, orbiters.cc's, or the development
/// server's), handed to the worker in [`MIRROR_VARIABLE`] by the app that starts it.
pub const MIRROR: &str = "https://orbiters.cc/downloads/desktop/models";
/// The variable the app sets for the worker: the mirror's folder (the feed's `models`).
pub const MIRROR_VARIABLE: &str = "ORBITERS_MODELS_MIRROR";
/// The mirror's folder under an update feed.
pub const MIRROR_FOLDER: &str = "models";

/// What a model file must be: its size and SHA-256 (lowercase hex). A file that differs is refused, wherever it came from.
/// The SHA-256 of each download is computed while it comes and logged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Expected {
    pub size: u64,
    pub sha256: Option<&'static str>,
}

/// Silero VAD's model (one file, [`VAD_URL`]). GitHub keeps no digest of assets uploaded before mid-2025: this is the
/// SHA-256 of the asset as downloaded on 2026-10-22 and again on 2026-12-12 (the copy the installer had put on this computer
/// matched).
pub const VAD: Expected = Expected { size: 2_313_101, sha256: Some("6b99cbfd39246b6706f98ec13c7c50c6b299181f2474fa05cbc8046acc274396") };
/// Parakeet's archive ([`ASR_URL`], bzip2 tar) as k2-fsa re-exported it on 2026-11-07: GitHub's own digest of the asset, checked
/// on 2026-12-12 against a download, unpacked and recognising speech with the worker. (The archive of before, 487,170,055
/// bytes, SHA-256 5793d0fd…16bf, is gone from GitHub: its unpacked files are still accepted, [`ASR_SIZE_SETS`].)
pub const ASR_ARCHIVE: Expected = Expected { size: 487_211_443, sha256: Some("1495e91b59d7fc53ddca91f3431758ec99f8fa253fdb0e1e851be0f72b14b0f9") };

/// A model Orbiters downloads: where its own copy is named, where it came from, and the bytes it must be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Model {
    /// Its file in the mirror's folder: named after the pinned SHA-256, so a new pin is a new file and a copy once served
    /// never changes.
    pub mirror_file: &'static str,
    pub upstream: &'static str,
    pub expected: Expected,
}

pub const VAD_MODEL: Model = Model { mirror_file: "silero_vad_v5-6b99cbfd.onnx", upstream: VAD_URL, expected: VAD };
pub const ASR_MODEL: Model = Model { mirror_file: "sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8-1495e91b.tar.bz2", upstream: ASR_URL, expected: ASR_ARCHIVE };
/// Every model the installer downloads (the release's check heads each, [`Model::sources`]).
pub const MODELS: [Model; 2] = [VAD_MODEL, ASR_MODEL];

/// Where a download came from, as a report may say it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// Orbiters' own copy.
    Mirror,
    /// The model's publisher.
    Upstream,
}

impl Model {
    /// Where to download it from, in order: Orbiters' copy in `mirror` (a folder's address) first, then the publisher's.
    pub fn sources(&self, mirror: &str) -> [(Source, String); 2] {
        [(Source::Mirror, format!("{}/{}", mirror.trim().trim_end_matches('/'), self.mirror_file)), (Source::Upstream, self.upstream.to_string())]
    }
}
