# Diagnostics reports

Orbiters' Unity tools (MCB, ReFit, My Avatar) send their own warnings and errors to the server, where admins read them on the
Issues page, filtered by tool. Enzo decided on 2026-12-02 that, the ecosystem being in beta, every tool reports by default with
rich context, and that Orbiters - N4N0 reports too. The person can turn it off.

## For members

- **On by default.** Settings › Privacy › **Send diagnostics to Orbiters**.
- **Nothing is sent before the person answered** (batch 1302): a card at the foot of the window has a checked box for the usage statistics and one
  for the error reports, with **What is sent?**, **Got it** and **Refuse all** (`pages/consent.rs`). Until "Got it", or a move of the switch in
  Settings, reports wait on this computer (at most 60); "Got it" sends them with the box checked and deletes them without. Whoever answered the
  notice of before is not asked again (`settings::OLD_NOTICES_COUNT`).
- **Turned off**: off at once, in every process, and still off after the app is ended right after (even before the settings
  are saved); nothing is collected any more, not even the log lines a report would carry; what was waiting, the crash records
  and what was sent are deleted. Turned on again, nothing from before or from while it was off goes.
- An unreadable settings file reads as off (PRIV-12, as the usage statistics).

## Contract

`POST {api}/bugs`, the contract the Unity tools and the server share:

```
{ "message", "severity": "INFO" | "WARN" | "ERROR", "errorType", "tool": "N4N0", "stackTrace", "userAgent": "Orbiters - N4N0 <version>",
  "browserInfo": { "toolVersion", "channel": "dev" | "stable", "os", "platform", "session", "kind": "log" | "event",
                   "trail": [ { "at", "level", "text" } ],
                   "vr": { "maker", "headset", "controllers", "chain" } } }
```

- `message` at most 4000 characters, `stackTrace` 12000, each trail line 300, 40 trail lines (oldest first); all masked.
- `vr` only on a report made while SteamVR ran, each part only when known (`diagnostics/vr_models.rs`): the model names SteamVR
  gives for the headset and both controllers, never a serial number. A word goes only if it is a known maker's or model's, or a
  short number right after one; any other is "?", a name without one is "other". `chain` is one of seven fixed texts ("Steam Link",
  "Virtual Desktop", "Meta Link"…). Read by the overlay (or the service, with the overlay off) when a device comes or goes, kept in
  the service's memory. A panic of the service itself and what the person writes in Report a problem go without it.
- `stackTrace` starts with the process (`service`, `window`, `overlay`, …) and where.
- **Auth**: `Authorization: Bearer <credential>` only when the account signed in on the report's environment now is the very
  account it was collected for; a 401 sends it again without it (the consent checked again first). Otherwise without it.

## How it works

`orbiters_core::diagnostics` (`crates/orbiters-core/src/diagnostics/`).

- **Consent** (`spool::State`, `<logs>/n4n0-app/reports-state.json`): the service writes it when the setting is applied
  (`Controller::apply_settings` → `diagnostics::setting_applied` → `choose`, and at start). Its id (`generation`) is a random
  128-bit number, never a count: new at every turn on, and at every start where the state is missing or does not read; then
  everything of before (queue, crash records, the run's mark and record, what was sent) is deleted under the lock. Every process
  reads the state (`spool::state`) before it keeps a trail line or a report; the sender reads it once a turn, again right before
  each request, and again under the queue's lock before each rewrite of the queue (a turn off meanwhile leaves the queue as the
  turn off made it). What was collected under another id is never sent.
- **A turn off cannot wait or fail**: first a mark in the service's memory (`spool::revoke`), then a small file of its own,
  written and flushed at once (`reports-off`, `spool::veto`), then the run's mark and crash record go; only then is the state
  written under the queue's lock. When that lock is held (2 s), the state is tried again every 0.5 s (`diagnostics-consent`
  thread) until it is written and what waited deleted; meanwhile every process reads off (the file), and nothing is kept,
  queued or sent. At a start, the file or the settings saying off means off (`enabled_at_start`), whichever reached the disk
  first. Only the person's turn on lifts it, once its new consent is written.
- **Origin by identity, not by time**: a collector keeps a line or a report only if it was made (this process's steady clock)
  after it saw the consent it holds (it looks every 0.2 s, and before each note); the trail ring is bound to its consent. A
  panic takes the consent first in the hook, before its backtrace is made: off then, nothing of it is a diagnostic's (the local
  panic log stays as it is); its crash record carries that id, is written only if that very consent still holds and the
  queue's lock is free at once (else dropped), and both readers (the sender, an unclean end's report) require the same id. The
  counts the log adds to a repeated line ("(N times)", "(N more before)") and the count of lost notes are not in reports.
- **The hook is the app's log** (`app_log`): each line feeds the trail; each warning, error and `or_log` failure becomes a report.
- **Other crates**: errors only, of `wgpu`, `wgpu_core`, `wgpu_hal`, `naga`, `egui_wgpu`, `eframe`, `egui_winit`, `winit`; never
  their warnings, never the drivers' debug layers, never `ureq`, `rustls`, `mdns_sd`, `tokio`, `cpal`. A line is cut to 1000
  bytes where it is formatted.
- **Threads**: a line costs its caller one `try_send` (a channel of 256). One thread a process (`Collector`) keeps the trail,
  folds a problem it queued within the hour (marked only once on disk), masks, and rewrites the queue
  (`reports.jsonl`, at most 60, the oldest non-error first) atomically under the lock. The service alone sends, one report every
  2 s (`send::Sender`).
- **Panics**: the panicking thread writes a small crash record of its own (`crash-*.json`): no lock, no queue, no masking there.
  The message only when it is a text of the source (`&'static str`), else a fixed text; the frames as functions and files from
  their crate on, nothing else. The sender masks and queues it.
- **Environment and account**: each report keeps the API it was collected for and an opaque key of the account signed in then
  (`account_key`: a digest of environment and account id, never the credential). It goes to that API only; with the credential
  only if the account signed in there now has the same key, anonymously otherwise.
- **Folded**: the same problem once an hour, also across a restart (`reports-sent.json`: digests and times only; a time in the
  future is forgotten; deleted when turned off).
- **Budget**: at most 200 reports a run, the last 50 errors only.
- **Back-off**: not reached, 408 or 429: the whole sender waits 30 s, doubling to 30 min, or `Retry-After` when longer. A 5xx
  holds that report alone (its own retry time) while the others go; dropped after 5 tries. Another 4xx drops it.
- **A run that ended without quitting**: the service's mark (`service-running.json`) holds the computer's boot time and, on
  Windows, the sign-in's logon id: only a mark of the same boot and the same sign-in is reported (`unclean-exit`). A sign-out or
  a restart is no crash. The mark exists only while diagnostics are on: turned off, it and the crash record are removed at once
  and nothing more is written; turned on, a new mark starts then, bound to the consent's id, and a mark or record of another id
  is never reported. **Its trail** is the service's lines of the local log after the marker line written when that consent and
  run began (`diagnostics: reports from here (consent <id>, run <run>)`, at every turn on and at each start while on), in the
  order of the file whatever their times, up to the first line of the run that reports it (`diagnostics: run <run> starts`), the
  last 40; no marker, no trail. **An end that left no word of its cause** (no crash, panic, error or exit code of its own) is read by what is around it
  (`diagnostics/unseen.rs`): the app opened again just before, no sign of life for minutes, or Windows out of memory is said as its
  cause; otherwise (the computer slept or stopped, another version replaced it, another program ended it) nothing points at the app, and it is
  a number of the usage statistics ("The run before"), not a report. Another start in between (the person opened the app again, SteamVR started it) is a line of it.
  A sign of life is taken every minute (last sign of life, private memory, installed app or a copy): the run
  and its consent first, then the memory sampled and the sign written beside the mark (`.alive`), then, under the run's lock, it
  becomes the mark only if that very consent and run still hold; else it is deleted (also at a turn off and at a start). No
  flush, and a quit's deadline starts before the mark is removed. The report says, by evidence only: an error the service stopped
  on (its kinds and codes), a crash (`service-crash.bin`, a 64-byte record mapped at start and written by the top-level exception
  filter with no call into the system, its page touched and locked in memory when armed (nothing is recorded if it cannot be;
  unlocked when disarmed, and a disarm during a write is finished by the next sign of life): the code, and the module only when it is one of a fixed list of the app's, Windows',
  the GPU drivers', SteamVR's and the codecs' file names, else "a module not of the app's list"), a panic of the main thread, or
  that the cause is unknown; a panic of another thread is a fact beside it. On Windows also: the exit code, when the capture worker
  was there to see it (1: ended by another program, as Task Manager does); the crash Windows itself wrote in its Application log;
  and from its System log (`around.rs`), around the last sign of life, a shutdown, a sign-out, sleep, a power cut, memory that ran
  out (the totals, the app's part and VRChat's, no other program) and a restart of the graphics driver, by kind and time alone.
  **Not reported**: a run last seen as Windows was shutting down or the person signing out, when nothing else is known of it (no
  crash, panic or error of its own, no crash in Windows' log, no exit code but those of such an end); the log says so.
- **Who holds the memory** (`holders.rs`): when little of the computer's memory is left, the mark and the log say what the app's own programs hold, by role, what VRChat holds, and how many other programs there are and what they hold together. No other program is named.
- **Memory Windows refuses** (`ended::crash::Memory`, the allocator of every process of the app): asked for again every 50 ms for
  5 s (asks of up to 256 MB) before it is a refusal, which ends the process as Rust does; the log counts the times it helped, and a
  refusal's record says the bytes asked for and what Windows had left. A record of a refusal the run lived through is only a fact
  when the run then ended with another code.
- **Builds**: a release build reports from `n4n0-app/`. A debug build reports nothing unless asked: `ORBITERS_DIAGNOSTICS_DEBUG=1`
  (to the app's environment, from `n4n0-app/debug/`), `ORBITERS_DIAGNOSTICS_API=<base>` (to a server under test, from
  `n4n0-app/override/`, never a credential).

## Known limits

- **Two Windows sessions on one profile** (one Windows profile signed in twice at once, e.g. through Remote Desktop): each
  session has its own service (the single-instance lock is per session) and both share the spool folder and the log. A turn off
  in one is read by the other at once through the shared file (nothing is kept, queued or sent there, and its heartbeat publishes
  no more), but the other's run is not told: its mark as it was last written and its armed crash record stay until it quits or
  its own setting changes. No single writer across sessions; not handled.

## Masking

`diagnostics::mask`, the rules of the Unity tools' `IssueRedactor`, applied before a report is queued, then cut. Stricter here:
VRChat ids (also the older ones), an instance's owner, group and nonce, the value of every JSON field whatever its name (a number
too when the field may hold a code), every other quoted text read one after the other, IPv4 and IPv6 addresses (not this
computer's own), the names the app knows (the VRChat account and its friends). A refused match is passed over whole: masking is
one pass over a line.

## Milestones

`diagnostics::event(what, &[Fact])`: `what` is a text of the source and each `Fact` a count, a duration, a measure, a word of the
source or a version (checked to be one): no free text can be given.

| Where | Events |
|---|---|
| Orbiters sign-in | could not start; signed in; signed in but the Unity tools' file not written; code refused; failed; link expired |
| Updates | newer version found; download failed; downloaded and ready; damaged; restarting to install (each with the version) |
| VRChat | started / closed; OSCQuery service found / lost; avatar parameters arriving / nothing received while VRChat runs |
| Captures | recording saved (kind, frames, keyframes, depth frames, length), or saved without keyframes; could not start |
| Sharing | capture sharing (what was asked, items, how it ended, how long) |
| Reconstruction | finished (splats, seconds, held-out dB); failed (a reason of a closed list: `diagnostics::reconstruction_reason`); worker stopped |
| Avatar gun | a hit (by a friend or not, the decision); allowed, refused or not answered by the player; the change applied or not |

## Tests

`cargo test -p orbiters-core --lib diagnostics`.
