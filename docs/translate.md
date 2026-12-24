# Live translation in VR

Enzo, 2026-11-13: "live ingame translation using the overlay. It would translate the text the user sees in VR in live and
placed roughly in the 3D space in the same way google translate makes". Turned on from the orbit menu (All tools,
Translation) or Settings (Translation in VR); off by default, and nothing of it runs while it is off.

## How it works

| Step | Where | What |
|---|---|---|
| Look | `orbiters-desktop/src/overlay/translate.rs`, thread "translate" | One persistent pair of SteamVR mirror streams (`EyeReader::read_pair_into`, buffers and staging textures kept). The middle 70 % of the left eye (the right eye's part wider), at most every 330 ms, paced to about a third of a thread on average; none while a menu of ours or SteamVR's dashboard is up, or while the head turns faster than 70°/s. Below-normal thread priority, ONNX Runtime threads that never spin. |
| Head | same | The head pose recorded each overlay turn, the one nearest the look's moment (15 ms before the read) is the head at capture. |
| Read | `orbiters-translate/src/ocr.rs`, `pipeline.rs` | PP-OCRv6 small detector on the area scaled to 960 px (rotated boxes, any angle, vertical Japanese too), our own translations masked grey; PP-OCRv6 small recogniser (Chinese, Japanese, English, 46 Latin languages); lines it is unsure of read again by the Korean and East Slavic PP-OCRv5 recognisers, whose reads count only in their own script. |
| Where to read | `pipeline/tiles.rs`, `pipeline.rs` `world_read_areas` | The middle of what BOTH eyes see (a headset's eyes see different outer edges: the middle of one eye is not it). A new view is read whole; while the head stays, looks read 960 px parts of it at their own scale, those with unread lines first, nearest to the gaze first, three times at most each, then what was never looked at closely; the whole again at least every third look. A closer look is one detector pass, like a whole one. |
| Join | `spelling.rs`, `track.rs` | A line counts once both eyes read it. The two eyes, and one look and the next, seldom read a long line letter for letter the same: readings that differ by a fifth of the letters at most are one line (never where a digit or a one-letter word differs), and each letter goes to the reading surest of it. A followed line changes its words only when two looks in a row say so. A line is shown after one look when both eyes read it at 97 % or more (four letters at least, not beside a line still unsure, not in a look that may be placed wrong), else after two that agree at 80 %. Never shown: a kana line with a character Japanese does not have (misread), and a piece of a line already followed. |
| Rows | `rows.rs`, `track.rs` | A label covers its own row only: it ends halfway to the letters of the rows above and below, those of this look and those followed. A label can still graze the next row, which is then read all the same. A row read surely (85 %) in both eyes, in one look with a neighbour that has settled since, is settled too: the neighbour's label may hide it from then on. Rows one above the other whose letters measure nearly alike (35 %) are written in one size, the middle one, and their labels end halfway between them. |
| Which | `language.rs` | Script first (kana: ja, Hangul: ko, Han: zh, Cyrillic: ru/uk), short-word lists for Latin languages; lines in the target language (or English, when "Leave English" is on), numbers and lone letters are left alone. |
| Place | `place.rs` | The line's two halves swept along the left eye's rays from 0.3 to 40 m, projected into the right eye with each eye's own field, compared by normalised cross-correlation: the distance is the best distinct match. Lines of one sign fit a plane (the text's tilt); a line alone faces the eye; a line the eyes cannot match goes on its ray at its neighbours' distance or 2 m, its size from its angular size. Each line is a world-anchored rectangle in SteamVR's standing space. |
| Follow | `track.rs` | Same text (or a close misread) near the same place is one line: its place takes 35 % of each new measurement. Missed twice where it should have been seen, it goes; out of view it stays 20 s; under its own translation it stays while a ring of what surrounds it looks the same. |
| Translate | `provider.rs`, `core.rs` | On a thread of its own, one batch at a time (up to 24 lines, strict JSON in and out), each text translated once (cache by text). |
| Draw | `paint.rs`, overlay turn | Word Lens' way: the original's place filled with the colour around it (edges fading into the surface, no frame), the translation in the original's text colour, as large as the original letters, shrunk then lengthened then wrapped to fit. At most 20 pooled overlays (`cc.orbiters.desktop.translate.N`, sort order 6, under the menus), the most central and nearest lines first, fading in and out over 180 ms. |

## On the desktop

Text in VRChat's window is translated over the game (`orbiters-desktop/src/overlay/orbit/desk_translate.rs`): one thread
reads looks, another follows the view and each line on every frame, the overlay's loop lays the windows. What is Windows' own
is in `desk_translate/win.rs`, what is a Mac's in `desk_translate/mac.rs`, with the same names; everything else is shared.

A translation on a flat picture (the desktop, and what a headset shows flat) stays in the room its line has (`paint.rs`
`Room`, `pipeline.rs` `clear_room`, `core.rs` `flat_room`): its own box, then what is bare round it, up to half way to the
letters of the next line. It is lengthened, then wrapped, then made smaller, never laid on another line's words. Boxes that
lie on each other (lines seen from the side) give way down to their own letters.

An answer that goes round in circles, names a token (`<unk>`) or is far longer than its source is refused
(`builtin.rs` `sensible`), and one that spoils an address or a name too (`Cache::put`): the sign keeps its own words, and the
line is not asked for again (`Core::refused`; until 2026-12-23 it was asked for without a pause while in view).

### On a Mac's desktop

- **The picture** is ScreenCaptureKit's of the game's window alone, so our own translations are never in it, at most 1080 of
  the game's rows (reading more took longer and read no better), without the title bar. Its permission is Screen Recording,
  which the overlay already has; nothing asks for another one.
- **The frames alone tell the view's turn** (`MOUSE_TELLS` false): the mouse's movement would need Input Monitoring. A
  translation goes where its own line was found (`Labels::by_lines`), and is taken away after 0.2 s of looking for it without
  finding it (`LineNow::missed`; one not looked for stays where the turn has it, unless whoever plays walked). A look is read half a second or more after it was
  taken, and whoever walks is elsewhere by then: its lines are looked for in much of the picture and at other sizes
  (`DeskFollower::walks`), and what the frames call a turn may be a step, so a line is tried both as turned past and as walked
  past. Its translation grows with it (`Shown::grown`: the panel's picture is stretched, nothing is painted anew), and is as
  large as its line was last read, not as when it was first painted (`Core::sized_as_read`; Windows' desktop keeps the first). Where none
  is found, the game's own words show; one cut by the picture's edge cannot be looked for and goes a second after it was last
  read or found, once whoever plays walked. A newer look's place is taken for a line at the
  edge or out of the picture that was not found lately (the turn alone carried it there, wrongly for whoever walked), and the
  size it was just read at is tried beside the one it was thought to have. Otherwise the look tells where to cut a
  line's picture (`Shown::read_dir`), never where its
  translation goes while the frames have it.
- **When a picture of ours shows**: about two frames of the display after it is laid. The follower counts how many of the
  game's frames that is (`frames_ahead`) and lays the translation where the view will be then. A turn at uneven frames is
  what still shows as an error; a turn above 0.45 rad/s is followed by the view alone.
- **Models and library** are Windows' pinned files (address, size, SHA-256). `libonnxruntime.dylib` 1.28.2 is Microsoft's
  arm64 build, beside the app's programs and signed with them: library validation loads it with no entitlement. The processor
  reads, not CoreML: a look takes 0.35 s against 0.3 to 5 s, starting 0.04 s against seconds, memory 0.15 GB against 0.5 to
  2.7 GB (M3, the reader alone).
- **Memory**: a model's memory is given back when translation stops only because the overlay's process starts with
  `MallocLargeCache=0`; macOS's allocator keeps 340 to 550 MB of freed blocks otherwise
  (`cargo run -p orbiters-translate --example translate_memory`).
- **Threads**: the follower is a person's own work (`USER_INTERACTIVE`), looks are below ordinary work but not "utility",
  which a busy Mac keeps to its slow cores (a look then took 8 to 11 s).
- **At rest** (`desk_rest.rs`): in the game no two frames are alike (stars, a mirror, a video), so "nothing changed" is asked
  of each line's own pixels. While the view stands still and every line's part is as it was read, nothing is read again but
  for a check now and then, and the follower looks for the lines only when their own rows of the picture change.
- **Looked at without the game**: `python3 tools/mac-overlay/check.py --only translate --films FOLDER --fps 17,30,60`
  over a room of signs that turns and walks (`game.c`), filmed as a person sees it and measured frame by frame by
  `cargo build -p orbiters-translate --example translate_film`. `game.c`'s `sky on` adds twinkling stars and a moving picture
  beside the signs (what rest costs in a world); `translate_board --log` draws a crowded log of updates, from the front and
  from the side, with the real translator.

## Translators

- **This computer** (default): an OpenAI-compatible server found on `127.0.0.1` at LM Studio's (1234), Ollama's (11434) or
  llama.cpp's (8080) port, looked for again every 15 s while none answers. Its model: the one chosen in Settings, else one
  made for translating (TranslateGemma, Hy-MT, MADLAD) or a Qwen/Gemma instruct model. Nothing leaves the computer.
- **AI server**: the same at an address typed in Settings (another computer of the network).
- **Orbiters**: `POST n4n0/assistant/translate` on Orbiters' server with the app's credential (below). Only after the
  person accepted "With Orbiters, the text you see in VR, other people's chat included, is sent to Orbiters to be
  translated."
- A model built into the app: not shipped, see `done3-translate.md` (the measured reason).

## Orbiters' route (contract)

`POST /n4n0/assistant/translate`, `Authorization: Bearer <website JWT or orbit- credential>`.

```json
{ "target": "en", "lines": [ { "text": "出口", "source": "ja" }, { "text": "Добро пожаловать" } ] }
```

At most 32 lines, 400 characters each, 4,000 in all. Answer `200 { "translations": ["Exit", "Welcome"] }`, one per line, in
order. Errors are the assistant's `{ code, message }`: `400 bad_request`, `401 unauthorized`, `403 unavailable` (AI features
turned off for the account), `429 rate_limited` (90 requests a minute), `429 quota_exhausted` (the daily allowance of
lines, Admin → AI `n4n0.dailyTranslations`, default 3,000, counted in the API process for the UTC day), `503 unavailable`.
The model is the one Admin → AI routes the `N4N0_TRANSLATE` feature to, else the cheapest platform model with a key
(Gemini 3.1 Flash Lite, then GPT-OSS 20B on Groq, then DeepSeek Flash). Nothing but usage is recorded.

## Testing

How much of what a person can read is translated, on still pictures given as both eyes would see them: `cargo run --release -p orbiters-translate --example translate_ruler -- <folder> --lines` (a folder of `<name>.png` with `<name>.tsv`, one labelled line a row; the file's header has the columns). It says for every line at which stage it was lost: found, read, both eyes, followed, shown.

- `cargo test -p orbiters-translate` (stand-in eyes rendered with the interface's painter: placement, stability, masking,
  colours, the local-server client against a loopback stand-in, batching); with the models in `ORBITERS_TRANSLATE_MODELS`,
  `-- --ignored` also reads the five scripts at angles and runs whole looks; `--test bench -- --ignored --nocapture` times
  the models on the sandbox's real VRChat eye pictures.
- Server: `node --test test/n4n0Translate.test.js`.
