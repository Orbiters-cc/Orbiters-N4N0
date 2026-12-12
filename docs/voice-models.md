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
- A failed install is reported (`log_error`, with its typed cause: sizes, HTTP status, server name; never a path).
- `cargo xtask check-models [--dev]` HEADs both addresses of each model; every `cargo xtask release` runs it first and
  stops when Orbiters' copy is not the pinned size, and warns when the publisher drifted.
- Installs of the files of before 2026-11-07 stay installed (`ASR_SIZE_SETS` accepts both sets, never a mix).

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
