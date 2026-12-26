# N4N0's speech models: pins and Orbiters' copy

The voice worker (`crates/orbiters-voice`) downloads two models when the person installs N4N0's ears: Silero VAD and
NVIDIA Parakeet TDT 0.6B v3 (int8, k2-fsa's sherpa-onnx export). Both are pinned in
`crates/orbiters-core/src/voice_pins.rs` by size and SHA-256.

## Why a copy of our own

k2-fsa replaced Parakeet's release asset on 2026-11-07 (487,170,055 bytes became 487,211,443; encoder and decoder were
re-exported). Every install refused the new file, as it should, for five weeks, and no report reached the Issues page
because the worker's refusal was only shown on the page and logged as information. Since batch 1214:

- The worker downloads from Orbiters' copy first (`{update feed}/models/<file>`, the app hands the folder over in
  `ORBITERS_MODELS_MIRROR`), and from the publisher only when the publisher's bytes are the same pinned file.
- A failed install is reported (`log_error`, with its typed cause: sizes, HTTP status, server name; never a path). An
  install that succeeded from the publisher after Orbiters' copy sent other bytes is reported once as a warning.
- A source that answers nothing for 20 s, or stops sending for 20 s with the connection open, is left for the next one
  (what came is kept); the worker's 60 s watchdog only covers what follows (unpacking).
- `cargo xtask check-models [--dev]` reads Orbiters' copy of each model whole and checks its size and SHA-256, and HEADs
  the publisher's; every `cargo xtask release` runs it first and stops when Orbiters' copy is not the pinned file, and
  warns when the publisher drifted.
- Installed models are checked by size, then the voice detector's and the recogniser's joiner's SHA-256 (the two sets'
  joiners are of one size), off the start-up thread, remembered for the service's run by path, size and times.
- Known, not handled: two workers driven at once on one models folder (the app runs one installer under the service's
  lock; there is no folder lock across processes), and the moment between removing the old recogniser folder and
  renaming the new one into place (cut there, the models show as not installed; the archive is removed only after the
  rename, so the next install unpacks it again without downloading).
- Installs of the files of before 2026-11-07 stay installed (`ASR_SIZE_SETS` accepts both sets, never a mix).

## What a flow waits to hear (batch 1239)

Automation's "When I say …" uses the same worker, microphone, voice detector and recogniser as the assistant (`crates/orbiters-voice/src/ear.rs`;
the comparing: `orbiters-n4n0-core/src/senses/phrases.rs`). While such a flow is on, the recogniser stays in memory. It recognises nothing while
nobody speaks. What is said stays in the worker: only which phrase it was leaves it.

Measured on 2026-12-26 with `orbiters-voice hear <job.json>` (it opens no microphone), a release build, on 40 read sentences a language of Google
FLEURS (CC BY 4.0), 45 phrases of one to three words waited for at once. Read sentences are not talk in a headset, with its microphone and noise.

| | Heard | Other words taken for one |
|---|---|---|
| English | 53 of 56 | 0 in 7.2 min |
| French | 39 of 44 | 0 in 7.9 min |
| German | 45 of 48 | 0 in 7.8 min |
| Spanish | 47 of 54 | 1 in 8.2 min |
| Portuguese (Brazil) | 47 of 48 | 0 in 8.5 min |
| Polish | 36 of 42 | 0 in 6.9 min |
| Russian | 45 of 47 | 0 in 8.0 min |

- Processor: under half a percent of one core in silence; 14 to 40 % of one core while somebody speaks (up to 55 % with builds running beside it).
- Memory: 740 MB with the recogniser loaded, 885 MB at most. After five minutes without a phrase to hear it is let go.
- Delay: from the start of the phrase's last word, 2.0 to 2.6 s in the middle, 4 s for the slowest tenth, since these sentences go on without a pause.
- Japanese, Korean and Chinese are not among the 25 languages this recogniser knows: the page says so when such a phrase is written.

A smaller model was tried for it, sherpa-onnx's keyword spotter (zipformer, GigaSpeech, 3.3 M): 50 MB and 2 % of a core, but 40 to 42 of the same 56
English phrases heard with 3 to 9 false ones, and the published ones know English or Chinese only. It is not used.

## The files

| Served as (under `downloads/desktop/models/`) | Bytes | SHA-256 |
|---|---|---|
| `silero_vad_v5-6b99cbfd.onnx` | 2,313,101 | `6b99cbfd39246b6706f98ec13c7c50c6b299181f2474fa05cbc8046acc274396` |
| `sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8-1495e91b.tar.bz2` | 487,211,443 | `1495e91b59d7fc53ddca91f3431758ec99f8fa253fdb0e1e851be0f72b14b0f9` |

A file's name carries the start of its SHA-256: a new pin is a new file, and a file once served never changes.

- Development: the server checkout's `docker-data/downloads/desktop/models/` (served at
  `http://127.0.0.1:4100/downloads/desktop/models/`).
- Production: `blackorbit@orbiters:/home/blackorbit/Orbiters/server/docker-data/downloads/desktop/models/` (served at
  `https://orbiters.cc/downloads/desktop/models/`). Copy under a temporary name, check its SHA-256 there, then rename:
  `scp <file> blackorbit@orbiters:<folder>/<file>.uploading`, `ssh blackorbit@orbiters 'cd <folder> && sha256sum
  <file>.uploading && mv <file>.uploading <file>'`. Adding a file there needs no restart.

## Changing a pin

1. Download the publisher's new file, unpack it, compare the recogniser's four files with `ASR_SIZES`, load it with
   `orbiters-voice transcribe <wav>` (with `ORBITERS_SETUP_SANDBOX` set to a folder holding it under
   `Local/Orbiters/Models`) and check the words.
2. Put it on both servers under its new name, change the pin (and `mirror_file`), add the old inner sizes to
   `ASR_SIZE_SETS` if installs of them work, and run `cargo xtask check-models` and `--dev`.
3. Licences: `THIRD_PARTY_NOTICES.md`, "Models downloaded when the person asks".
