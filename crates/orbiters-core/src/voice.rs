//! N4N0's ears: the voice worker (`orbiters-voice`) and its protocol, JSON lines with commands on its stdin and events on
//! its stdout. The worker opens the microphone only while N4N0 listens (or while the wake word is on), finds sentences
//! with Silero VAD and transcribes them on this computer with NVIDIA Parakeet (through sherpa-onnx, loaded when a
//! sentence needs it and let go after ten idle minutes); nothing it hears is kept or sent anywhere by the worker itself.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Silero VAD's model in the models folder ([`crate::paths::models_dir`]).
pub const VAD_FILE: &str = "silero_vad_v5.onnx";
/// The speech recogniser's folder in the models folder.
pub const ASR_DIR: &str = "sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8";
/// The recogniser's files in its folder.
pub const ASR_FILES: [&str; 4] = ["encoder.int8.onnx", "decoder.int8.onnx", "joiner.int8.onnx", "tokens.txt"];
pub use crate::voice_pins::*;

/// The mirror's folder: [`MIRROR_VARIABLE`] when the app set it, else orbiters.cc's.
pub fn mirror() -> String {
    std::env::var(MIRROR_VARIABLE).ok().map(|m| m.trim().trim_end_matches('/').to_string()).filter(|m| !m.is_empty()).unwrap_or_else(|| MIRROR.into())
}

/// The recogniser's files ([`ASR_FILES`], in that order) as the pinned archive holds them.
pub const ASR_SIZES: [u64; 4] = [652_282_294, 11_845_274, 6_355_277, 93_939];
/// Every set of the recogniser's files that works, as one install holds them: the pinned archive's ([`ASR_SIZES`]), and the
/// archive's of before 2026-11-07 (installs from then keep theirs: nothing to download again). A mix of two sets is damaged.
pub const ASR_SIZE_SETS: [[u64; 4]; 2] = [ASR_SIZES, [652_184_281, 11_845_275, 6_355_277, 93_939]];
/// Bytes to download, for the progress shown before the server says.
pub const DOWNLOAD_BYTES: u64 = VAD.size + ASR_ARCHIVE.size;

/// Why the models could not be installed, as the worker tells the app and the app reports it: the kind, sizes and
/// statuses, the model's file and the server's name, never a path of the person's computer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum InstallCause {
    /// The server sends a file of another size than the pinned one (`actual`: the size it says; `None`: it did not say, and
    /// sent more than the pinned size).
    Size { file: String, host: String, source: Source, expected: u64, actual: Option<u64> },
    /// The file is of its size but not the pinned bytes.
    Digest { file: String, host: String, source: Source, size: u64 },
    /// The server answered with an HTTP status other than the file.
    Http { file: String, host: String, source: Source, status: u16 },
    /// The connection failed or stopped (the next try goes on from what came).
    Network { file: String, host: String, source: Source, have: u64, expected: u64 },
    /// The server sent nothing for a while (no answer, or the body stopped without the connection closing): the next source
    /// is tried, and the next try goes on from what came.
    Silent { file: String, host: String, source: Source, have: u64, expected: u64 },
    /// The pinned archive did not unpack as it should.
    Archive,
    /// Writing the models to the disk failed (`code`: the system's error number, if any).
    Disk { code: Option<i32> },
    /// Nothing came for a minute: the worker gave up (the next try goes on from what came).
    Stalled,
    /// Something else went wrong (its words are not reported).
    Other,
}

impl InstallCause {
    /// The server's name in `url` (no path, no query).
    pub fn host_of(url: &str) -> String {
        let rest = url.split_once("://").map_or(url, |(_, r)| r);
        rest.split(['/', '?', '#']).next().unwrap_or_default().rsplit('@').next().unwrap_or_default().to_ascii_lowercase()
    }
}

/// The servers a report may name; any other is "another server" (an address set for a test may be anyone's).
const KNOWN_HOSTS: [&str; 6] = ["orbiters.cc", "127.0.0.1:4100", "localhost:4100", "github.com", "release-assets.githubusercontent.com", "objects.githubusercontent.com"];
/// The files a report may name.
const KNOWN_FILES: [&str; 2] = [VAD_FILE, "sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8.tar.bz2"];

fn known(text: &str, list: &[&'static str], other: &'static str) -> &'static str {
    // Orbiters' copy is named after its hash (which a report's masking hides): the model's own name says the same.
    let text = MODELS.iter().find(|m| m.mirror_file == text).map_or(text, |m| m.upstream.rsplit('/').next().unwrap_or(text));
    list.iter().copied().find(|k| *k == text).unwrap_or(other)
}

/// What the log and a report say: known names and numbers only.
impl crate::app_log::Plain for InstallCause {
    fn plain(&self) -> String {
        let at = |file: &str, host: &str, source: &Source| {
            let source = match source { Source::Mirror => "mirror", Source::Upstream => "upstream" }; // i18n: not shown (the log)
            format!("{} from {} ({source})", known(file, &KNOWN_FILES, "another file"), known(host, &KNOWN_HOSTS, "another server")) // i18n: not shown (the log)
        };
        match self {
            InstallCause::Size { file, host, source, expected, actual } => {
                let actual = actual.map_or_else(|| format!("more than {expected}"), |a| a.to_string()); // i18n: not shown (the log)
                format!("size mismatch: {}: {actual} bytes, {expected} pinned", at(file, host, source)) // i18n: not shown (the log)
            }
            InstallCause::Digest { file, host, source, size } => format!("SHA-256 mismatch: {}: {size} bytes of other content", at(file, host, source)), // i18n: not shown (the log)
            InstallCause::Http { file, host, source, status } => format!("HTTP {status}: {}", at(file, host, source)), // i18n: not shown (the log)
            InstallCause::Network { file, host, source, have, expected } => format!("connection failed: {} at {have} of {expected} bytes", at(file, host, source)), // i18n: not shown (the log)
            InstallCause::Silent { file, host, source, have, expected } => format!("server went silent: {} at {have} of {expected} bytes", at(file, host, source)), // i18n: not shown (the log)
            InstallCause::Archive => "the pinned archive did not unpack".into(), // i18n: not shown (the log)
            InstallCause::Disk { code } => format!("disk error (os {})", code.map_or("none".into(), |c| c.to_string())), // i18n: not shown (the log)
            InstallCause::Stalled => "the download stalled (nothing for a minute)".into(), // i18n: not shown (the log)
            InstallCause::Other => "an unexpected error".into(), // i18n: not shown (the log)
        }
    }
}

impl std::fmt::Display for InstallCause {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&crate::app_log::Plain::plain(self))
    }
}

/// Several causes (each source tried), as one line.
pub struct Causes<'a>(pub &'a [InstallCause]);

impl std::fmt::Display for Causes<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&crate::app_log::Plain::plain(self))
    }
}

impl crate::app_log::Plain for Causes<'_> {
    fn plain(&self) -> String {
        if self.0.is_empty() {
            return "no cause given".into(); // i18n: not shown (the log)
        }
        self.0.iter().map(crate::app_log::Plain::plain).collect::<Vec<_>>().join("; then ") // i18n: not shown (the log)
    }
}

/// Audio the worker works on.
pub const SAMPLE_RATE: u32 = 16_000;

/// The joiner's SHA-256 in each set of [`ASR_SIZE_SETS`] (in that order): the joiners of the two sets are of one size, so
/// only their content tells them apart (an old joiner beside the new encoder and decoder is damaged).
pub const ASR_JOINER_SHA256: [&str; 2] = [
    "cbd02f3696e9944970111fb439d9c3fd365a80374565f13f2b9c7007d253fc98",
    "3164c13fc2821009440d20fcb5fdc78bff28b4db2f8d0f0b329101719c0948b3",
];

/// What the installed files must be: the VAD, and each set of the recogniser's files with its joiner's SHA-256.
struct InstalledPins<'a> {
    vad: Expected,
    sets: &'a [[u64; 4]],
    joiners: &'a [&'a str],
}

const INSTALLED_PINS: InstalledPins<'static> = InstalledPins { vad: VAD, sets: &ASR_SIZE_SETS, joiners: &ASR_JOINER_SHA256 };

/// Whether the models are complete in `models`: every file there, of its size, the VAD and the recogniser's joiner of
/// their pinned content (a cut download, a truncated copy or a file of another set is not installed, and the installer
/// repairs it). The recogniser's files are whole when all four are of one set of [`ASR_SIZE_SETS`].
///
/// The first look at a file hashes it (8.4 MB in all, some 30 ms): call it off threads that must answer at once. Later
/// looks at a file of the same size and times take the digest from memory.
pub fn installed(models: &Path) -> bool {
    damaged(models).is_empty()
}

/// The model files missing from `models`, not of their size, or (the VAD and the joiner) not of their pinned content.
pub fn damaged(models: &Path) -> Vec<String> {
    damaged_against(models, &INSTALLED_PINS)
}

/// [`installed`] by the files' sizes alone, at once (no hashing): what a start shows until [`installed`] has answered.
pub fn installed_by_sizes(models: &Path) -> bool {
    damaged_by_sizes(models, INSTALLED_PINS.vad.size, INSTALLED_PINS.sets).0.is_empty()
}

/// A file's SHA-256, remembered by its path, size and times (a file replaced or rewritten is hashed again).
fn digest_of(path: &Path) -> Option<String> {
    use sha2::{Digest, Sha256};
    use std::collections::HashMap;
    use std::sync::Mutex;
    type Key = (u64, Option<std::time::SystemTime>, Option<std::time::SystemTime>);
    static SEEN: Mutex<Option<HashMap<PathBuf, (Key, String)>>> = Mutex::new(None);
    let meta = std::fs::metadata(path).ok().filter(|m| m.is_file())?;
    let key: Key = (meta.len(), meta.modified().ok(), meta.created().ok());
    if let Some((k, digest)) = SEEN.lock().ok()?.as_ref().and_then(|m| m.get(path)) {
        if *k == key {
            return Some(digest.clone());
        }
    }
    let mut file = std::fs::File::open(path).ok()?;
    let mut hasher = Sha256::new();
    std::io::copy(&mut file, &mut hasher).ok()?;
    let digest = format!("{:x}", hasher.finalize());
    SEEN.lock().ok()?.get_or_insert_with(HashMap::new).insert(path.to_path_buf(), (key, digest.clone()));
    Some(digest)
}

/// [`damaged`] against `pins`.
fn damaged_against(models: &Path, pins: &InstalledPins) -> Vec<String> {
    let (mut out, set) = damaged_by_sizes(models, pins.vad.size, pins.sets);
    if !out.iter().any(|f| f == VAD_FILE) && pins.vad.sha256.is_some_and(|pinned| digest_of(&models.join(VAD_FILE)).as_deref() != Some(pinned)) {
        out.push(VAD_FILE.to_string());
    }
    let joiner = format!("{ASR_DIR}/{}", ASR_FILES[2]);
    if !out.contains(&joiner) {
        if let Some(pinned) = pins.joiners.get(set) {
            if digest_of(&models.join(ASR_DIR).join(ASR_FILES[2])).as_deref() != Some(*pinned) {
                out.push(joiner);
            }
        }
    }
    out
}

/// The files of `models` missing or not of their size for the VAD's size `vad` and the recogniser's sets `sets` (the first is
/// the pinned one), and the set the recogniser's files were measured against: the one whose encoder and decoder they have
/// (those differ between the sets), else the one they are closest to (the pinned one when as close to both).
fn damaged_by_sizes(models: &Path, vad: u64, sets: &[[u64; 4]]) -> (Vec<String>, usize) {
    let size = |p: PathBuf| std::fs::metadata(p).ok().filter(|m| m.is_file()).map(|m| m.len());
    let mut out = Vec::new();
    if size(models.join(VAD_FILE)) != Some(vad) {
        out.push(VAD_FILE.to_string());
    }
    let found: Vec<Option<u64>> = ASR_FILES.iter().map(|name| size(models.join(ASR_DIR).join(name))).collect();
    let matching = |set: &[u64; 4]| set.iter().zip(&found).filter(|(e, f)| Some(**e) == **f).count();
    let generation = sets.iter().position(|set| found[0] == Some(set[0]) && found[1] == Some(set[1]));
    let closest = generation.unwrap_or_else(|| {
        let mut closest = 0;
        for (i, set) in sets.iter().enumerate().skip(1) {
            if matching(set) > matching(&sets[closest]) {
                closest = i;
            }
        }
        closest
    });
    for ((name, expected), found) in ASR_FILES.iter().zip(&sets[closest]).zip(&found) {
        if *found != Some(*expected) {
            out.push(format!("{ASR_DIR}/{name}"));
        }
    }
    (out, closest)
}

/// [`VoiceCommand::Listen`]'s `live` in lines that lack it.
fn live_default() -> bool {
    true
}

/// Service → voice worker.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum VoiceCommand {
    /// Gets ready with the models of `models` (Silero VAD loads now, the recogniser when a sentence needs it); `mic`
    /// is a capture endpoint id (`None`: the Windows default). `wake_words` are the words that wake N4N0: a long
    /// sentence heard for the wake word is transcribed whole only when its start holds one.
    Start {
        models: PathBuf,
        mic: Option<String>,
        wake_word: bool,
        #[serde(default)]
        wake_words: Vec<String>,
    },
    /// Another microphone (`None`: the Windows default), without loading anything again.
    Mic {
        mic: Option<String>,
    },
    /// Listens for a sentence for N4N0: until [`VoiceCommand::Finish`] when `hold`, else until the sentence ends. The
    /// worker answers every listen with one [`VoiceEvent::Heard`] carrying its `id`, unless it is cancelled.
    Listen {
        hold: bool,
        #[serde(default)]
        id: u64,
        /// Someone reads the sentence as it is spoken (the Ask page): the worker sends what it heard so far
        /// ([`VoiceEvent::Provisional`]). Without, only the whole sentence is transcribed. Lines from before it: on.
        #[serde(default = "live_default")]
        live: bool,
    },
    /// The held sentence is complete: transcribe it.
    Finish,
    /// Someone is about to talk (an assistant surface opened: batch 1201 A): the recogniser loads now unless it is there, so
    /// the first sentence does not wait for it. Nothing is listened to.
    Warm,
    /// Forget the sentence being listened to: no [`VoiceEvent::Heard`] answers it.
    Cancel,
    /// Transcribe every sentence heard (the service looks for the wake word, `words`), or stop.
    WakeWord {
        on: bool,
        #[serde(default)]
        words: Vec<String>,
    },
    /// Listens for these phrases in all that is said, for the flows that start by them (batch 1239); none: no more.
    Phrases {
        phrases: Vec<String>,
    },
    /// Downloads the models into `models`, then quits: what is missing or not of its size, or with `repair` all of it
    /// (models that are whole in size but fail to load). [`VoiceCommand::Cancel`] or [`VoiceCommand::Quit`] stop it;
    /// what was downloaded is kept and the next install goes on from there.
    Install {
        models: PathBuf,
        #[serde(default)]
        repair: bool,
    },
    Quit,
}

impl VoiceCommand {
    pub fn to_line(&self) -> String {
        serde_json::to_string(self).expect("serializable")
    }
}

/// Voice worker → service.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum VoiceEvent {
    /// Replaceable words for the current listen; never a committed sentence.
    Provisional { listen: u64, text: String },
    /// Capture has ended; the final decode is running without holding the microphone.
    Finalizing { listen: u64 },
    /// The models are loaded.
    Ready {
        engine: String,
        load_ms: u32,
    },
    /// The microphone opened (its name) or closed (`None`).
    Mic {
        name: Option<String>,
    },
    /// Someone started or stopped speaking.
    Speech {
        active: bool,
    },
    /// Nothing at all came from the open microphone for a moment since listen `listen` began (`silent`), or something does
    /// again: the person is told, and may choose another microphone. A quiet room says so too, until someone speaks.
    Silent {
        listen: u64,
        silent: bool,
    },
    /// The microphone's level while N4N0 listens (0 to 1), about ten times a second.
    Level {
        level: f32,
    },
    /// A transcribed sentence: the one N4N0 listened for (`for_n4n0`, answering listen `listen`), or one heard while the
    /// wake word is on (`listen` 0). An empty text for N4N0 means nothing was said.
    Heard {
        text: String,
        for_n4n0: bool,
        seconds: f32,
        decode_ms: u32,
        #[serde(default)]
        listen: u64,
    },
    /// These of the phrases of [`VoiceCommand::Phrases`] were said, `after_ms` ago. Nothing else of the sentence leaves the worker.
    Said {
        phrases: Vec<String>,
        after_ms: u32,
    },
    /// The speech recogniser (about 700 MB) was read into memory (`loaded`), or let go: after five idle minutes, or when it
    /// could not load. [`VoiceEvent::Ready`] comes earlier, once the voice detector alone is loaded (batch 1208: the
    /// footprint's switch says what Off gives back from this, not from the worker's size).
    Recognizer {
        loaded: bool,
    },
    /// The model download's progress (0 to 1).
    Installing {
        fraction: f32,
    },
    Installed,
    /// A model came whole from a later source after an earlier one sent other bytes than the pinned ones (`causes`, of that
    /// earlier source): the install goes on, and the app reports it once, so a damaged copy of Orbiters' is known.
    Recovered {
        causes: Vec<InstallCause>,
    },
    Error {
        message: String,
        /// Why an install failed, one cause per source tried (none for other errors, and in lines from before them).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        causes: Vec<InstallCause>,
        /// The installed models did not load (the voice detector, or the recogniser): counted like a worker that stopped
        /// while loading them, twice asks for a repair.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        load: bool,
    },
}

impl VoiceEvent {
    pub fn to_line(&self) -> String {
        serde_json::to_string(self).expect("serializable")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        let c = VoiceCommand::Start { models: PathBuf::from("m"), mic: None, wake_word: true, wake_words: vec!["nano".into()] };
        assert_eq!(serde_json::from_str::<VoiceCommand>(&c.to_line()).unwrap(), c);
        // Lines from before the wake words, the microphone switch and repairs still read.
        assert_eq!(
            serde_json::from_str::<VoiceCommand>(r#"{"type":"start","models":"m","mic":null,"wake_word":false}"#).unwrap(),
            VoiceCommand::Start { models: PathBuf::from("m"), mic: None, wake_word: false, wake_words: vec![] }
        );
        assert_eq!(
            serde_json::from_str::<VoiceCommand>(r#"{"type":"install","models":"m"}"#).unwrap(),
            VoiceCommand::Install { models: PathBuf::from("m"), repair: false }
        );
        assert_eq!(serde_json::from_str::<VoiceCommand>(r#"{"type":"wake_word","on":true}"#).unwrap(), VoiceCommand::WakeWord { on: true, words: vec![] });
        let m = VoiceCommand::Mic { mic: Some("{0.0.1.00000000}.{abc}".into()) };
        assert_eq!(serde_json::from_str::<VoiceCommand>(&m.to_line()).unwrap(), m);
        let e = VoiceEvent::Heard { text: "Nano, mets mon sweat".into(), for_n4n0: false, seconds: 1.5, decode_ms: 120, listen: 0 };
        assert_eq!(serde_json::from_str::<VoiceEvent>(&e.to_line()).unwrap(), e);
        let l = VoiceCommand::Listen { hold: true, id: 7, live: false };
        assert_eq!(serde_json::from_str::<VoiceCommand>(&l.to_line()).unwrap(), l);
        // Lines from before listens were numbered still read.
        assert_eq!(serde_json::from_str::<VoiceCommand>(r#"{"type":"listen","hold":false}"#).unwrap(), VoiceCommand::Listen { hold: false, id: 0, live: true });
        assert!(!installed(Path::new("does-not-exist")));
    }

    #[test]
    fn a_model_of_the_wrong_size_is_not_installed() {
        let dir = std::env::temp_dir().join(format!("orbiters-voice-models-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(ASR_DIR)).unwrap();
        assert_eq!(damaged(&dir).len(), 5);
        // A cut download of the VAD (the recogniser's files are too big to make here).
        let vad = std::fs::File::create(dir.join(VAD_FILE)).unwrap();
        vad.set_len(VAD.size - 1).unwrap();
        assert!(damaged(&dir).contains(&VAD_FILE.to_string()));
        vad.set_len(VAD.size).unwrap();
        drop(vad);
        // Of its size, and zeros: not the pinned content either (batch 1214, Astra #3).
        let left = damaged(&dir);
        assert_eq!(left.len(), 5);
        assert!(left.contains(&VAD_FILE.to_string()) && installed_by_sizes(&dir) == false, "{left:?}");
        assert!(damaged_by_sizes(&dir, VAD.size, &ASR_SIZE_SETS).0.iter().all(|f| f.starts_with(ASR_DIR)), "by sizes, only the recogniser's");
        // A folder where a file belongs is not one.
        std::fs::create_dir_all(dir.join(ASR_DIR).join("tokens.txt")).unwrap();
        assert_eq!(damaged(&dir).len(), 5);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_pins_are_the_archive_checked_on_2026_12_12_and_its_copy_is_named_after_it() {
        // GitHub's digest of the asset k2-fsa put up on 2026-11-07 (the one of before, 487,170,055 bytes, is gone).
        assert_eq!(ASR_ARCHIVE, Expected { size: 487_211_443, sha256: Some("1495e91b59d7fc53ddca91f3431758ec99f8fa253fdb0e1e851be0f72b14b0f9") });
        assert_eq!(ASR_SIZES, [652_282_294, 11_845_274, 6_355_277, 93_939]);
        assert_eq!(ASR_SIZE_SETS[0], ASR_SIZES);
        assert_eq!(ASR_SIZE_SETS[1], [652_184_281, 11_845_275, 6_355_277, 93_939]);
        assert_eq!(VAD, Expected { size: 2_313_101, sha256: Some("6b99cbfd39246b6706f98ec13c7c50c6b299181f2474fa05cbc8046acc274396") });
        for model in MODELS {
            let pinned = model.expected.sha256.expect("every model is pinned by its SHA-256");
            // A new pin is a new file in the mirror: a copy once served never changes under an installed app.
            assert!(model.mirror_file.contains(&pinned[..8]), "{} is not named after {pinned}", model.mirror_file);
        }
        assert_eq!(DOWNLOAD_BYTES, 2_313_101 + 487_211_443);
    }

    #[test]
    fn orbiters_copy_comes_first_then_the_publisher() {
        let [(first, mirror), (second, upstream)] = ASR_MODEL.sources("http://127.0.0.1:4100/downloads/desktop/models/");
        assert_eq!((first, second), (Source::Mirror, Source::Upstream));
        assert_eq!(mirror, "http://127.0.0.1:4100/downloads/desktop/models/sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8-1495e91b.tar.bz2");
        assert_eq!(upstream, ASR_URL);
        assert_eq!(VAD_MODEL.sources(MIRROR)[0].1, "https://orbiters.cc/downloads/desktop/models/silero_vad_v5-6b99cbfd.onnx");
    }

    #[test]
    fn a_cause_says_sizes_and_known_servers_only() {
        use crate::app_log::Plain;
        let cause = InstallCause::Size {
            file: "sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8.tar.bz2".into(),
            host: InstallCause::host_of("https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/x.tar.bz2"),
            source: Source::Upstream,
            expected: 487_211_443,
            actual: Some(487_170_055),
        };
        let said = cause.plain();
        assert_eq!(said, "size mismatch: sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8.tar.bz2 from github.com (upstream): 487170055 bytes, 487211443 pinned");
        // A server or file set for a test (or anything else) is never named.
        let odd = InstallCause::Http { file: r"C:\Users\someone\x".into(), host: InstallCause::host_of("https://user:pw@someone.example/x?y"), source: Source::Mirror, status: 404 };
        assert_eq!(odd.plain(), "HTTP 404: another file from another server (mirror)");
        assert_eq!(InstallCause::host_of("http://127.0.0.1:4100/downloads/desktop/models/a"), "127.0.0.1:4100");
        let both = [odd, cause];
        assert!(Causes(&both).plain().contains("; then size mismatch"));
        // Orbiters' copy is said by the model's name (its own is a hash, which a report's masking hides).
        let mirror = InstallCause::Network { file: ASR_MODEL.mirror_file.into(), host: "orbiters.cc".into(), source: Source::Mirror, have: 0, expected: 9 };
        assert_eq!(mirror.plain(), "connection failed: sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8.tar.bz2 from orbiters.cc (mirror) at 0 of 9 bytes");
        let silent = InstallCause::Silent { file: VAD_MODEL.mirror_file.into(), host: "orbiters.cc".into(), source: Source::Mirror, have: 5, expected: 9 };
        assert_eq!(silent.plain(), "server went silent: silero_vad_v5.onnx from orbiters.cc (mirror) at 5 of 9 bytes");
        // The worker's line reads back as it was written.
        let line = serde_json::to_string(&both[1]).unwrap();
        assert_eq!(serde_json::from_str::<InstallCause>(&line).unwrap(), both[1]);
    }

    #[test]
    fn either_set_of_recogniser_files_is_installed_but_never_a_mix() {
        use sha2::{Digest, Sha256};
        let dir = std::env::temp_dir().join(format!("orbiters-voice-sets-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(ASR_DIR)).unwrap();
        let sha = |bytes: &[u8]| format!("{:x}", Sha256::digest(bytes));
        // Small stand-ins for the two sets (pinned first): the joiners of one size and other content, as the real ones.
        let sets = [[10, 20, 30, 40], [11, 19, 30, 40]];
        let joiners = [vec![b'n'; 30], vec![b'o'; 30]];
        let (vad, other_vad) = (b"vad".to_vec(), b"VAD".to_vec());
        let (vad_pin, joiner_pins) = (sha(&vad), [sha(&joiners[0]), sha(&joiners[1])]);
        let pins = InstalledPins { vad: Expected { size: 3, sha256: Some(Box::leak(vad_pin.into_boxed_str())) }, sets: &sets, joiners: &[&joiner_pins[0], &joiner_pins[1]] };
        // The digest is remembered by size and times, and a rewrite of the same size within the file times' tick reads as the
        // same file (an install never rewrites a model that fast). Each rewrite here gets a modified time of its own, a second
        // after the last, as the files of two installs have: a pause of 20 ms was not always a new time on a loaded machine.
        let stamps = std::cell::Cell::new(0u64);
        let stamp = |path: &std::path::Path| {
            stamps.set(stamps.get() + 1);
            let at = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000 + stamps.get());
            std::fs::File::options().write(true).open(path).unwrap().set_modified(at).unwrap();
        };
        let write = |sizes: [u64; 4], joiner: &[u8]| {
            for (name, size) in ASR_FILES.iter().zip(sizes) {
                let path = dir.join(ASR_DIR).join(name);
                if *name == ASR_FILES[2] {
                    std::fs::write(&path, joiner).unwrap();
                } else {
                    std::fs::File::create(&path).unwrap().set_len(size).unwrap();
                }
                stamp(path.as_path());
            }
        };
        std::fs::write(dir.join(VAD_FILE), &vad).unwrap();
        stamp(dir.join(VAD_FILE).as_path());
        write(sets[0], &joiners[0]);
        assert!(damaged_against(&dir, &pins).is_empty());
        // An install of before the re-export keeps its files: nothing to download again.
        write(sets[1], &joiners[1]);
        assert!(damaged_against(&dir, &pins).is_empty());
        // The new encoder over the old decoder is neither.
        write([10, 19, 30, 40], &joiners[0]);
        let left = damaged_against(&dir, &pins);
        assert_eq!(left.len(), 1, "{left:?}");
        // A cut encoder of the old set: that one file.
        write([5, 19, 30, 40], &joiners[1]);
        assert_eq!(damaged_against(&dir, &pins), vec![format!("{ASR_DIR}/encoder.int8.onnx")]);
        // Swapped joiners: the sizes say whole, the content does not (Astra #3).
        write(sets[0], &joiners[1]);
        assert_eq!(damaged_against(&dir, &pins), vec![format!("{ASR_DIR}/joiner.int8.onnx")]);
        write(sets[1], &joiners[0]);
        assert_eq!(damaged_against(&dir, &pins), vec![format!("{ASR_DIR}/joiner.int8.onnx")]);
        assert!(damaged_by_sizes(&dir, 3, &sets).0.is_empty(), "by sizes alone it passes");
        // A VAD of its size and other content.
        write(sets[1], &joiners[1]);
        // Each rewrite gets its own time as `write`'s do.
        let put_vad = |bytes: &[u8]| {
            std::fs::write(dir.join(VAD_FILE), bytes).unwrap();
            stamp(dir.join(VAD_FILE).as_path());
        };
        put_vad(&other_vad);
        assert_eq!(damaged_against(&dir, &pins), vec![VAD_FILE.to_string()]);
        put_vad(&vad);
        assert!(damaged_against(&dir, &pins).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_installed_pins_are_the_two_sets_joiners() {
        assert_eq!(ASR_JOINER_SHA256.len(), ASR_SIZE_SETS.len());
        assert_eq!(INSTALLED_PINS.vad, VAD);
    }
}
