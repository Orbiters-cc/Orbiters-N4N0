# Diagnostics reports

Orbiters' Unity tools (MCB, ReFit, My Avatar) send their own warnings and errors to the server, where admins read them on the
Issues page, filtered by tool. Enzo decided on 2026-12-02 that, the ecosystem being in beta, every tool reports by default with
rich context, and that Orbiters - N4N0 reports too. The person can turn it off.

## For members

- **On by default.** Settings › Privacy › **Send diagnostics to Orbiters**.
- **Nothing is sent before the person was told once**: a small card at the foot of the window, after the usage statistics' one,
  says "Error reports are on", with **What is sent?**, **Turn off** and **Got it**. Until it is answered, or the switch is moved in
  Settings, reports wait on this computer (at most 60).
- **Turned off**: nothing is collected any more, not even the log lines a report would carry; what was waiting, the crash
  records and what was sent are deleted. Turned on again, nothing from before or from while it was off goes.
- An unreadable settings file reads as off (PRIV-12, as the usage statistics).

## Contract

`POST {api}/bugs`, the contract the Unity tools and the server share:

```
{ "message", "severity": "INFO" | "WARN" | "ERROR", "errorType", "tool": "N4N0", "stackTrace", "userAgent": "Orbiters - N4N0 <version>",
  "browserInfo": { "toolVersion", "channel": "dev" | "stable", "os", "platform", "session", "kind": "log" | "event",
                   "trail": [ { "at", "level", "text" } ] } }
```

- `message` at most 4000 characters, `stackTrace` 12000, each trail line 300, 40 trail lines (oldest first); all masked.
- `stackTrace` starts with the process (`service`, `window`, `overlay`, …) and where.
- **Auth**: `Authorization: Bearer <credential>` only when the account signed in on the report's environment now is the very
  account it was collected for; a 401 sends it again without it (the consent checked again first). Otherwise without it.

## How it works

`orbiters_core::diagnostics` (`crates/orbiters-core/src/diagnostics/`).

- **Consent** (`spool::State`, `<logs>/n4n0-app/reports-state.json`): the service writes it when the setting is applied
  (`Controller::apply_settings` → `diagnostics::setting_applied`, and at start). Every process reads it before it keeps a trail
  line or a report; each turn off or on is a new generation, and the sender drops a report of another generation. The sender
  reads it once a turn and again right before each request.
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
  Windows, the sign-in's logon id: only a mark of the same boot and the same sign-in is reported (`unclean-exit`, with that run's
  last 40 log lines). A sign-out or a restart is no crash. The mark exists only while diagnostics are on: turned off, it and the
  crash record are removed at once and nothing more is written; turned on, a new mark starts then, bound to the consent's
  generation, and a mark or record of another generation is never reported. Its trail lines are kept by their own times. The
  mark is rewritten every minute (last sign of life, private memory, installed app or a copy) without a flush, outside the lock a
  quit takes, and a quit's deadline starts before it is removed. The report says, by evidence only: an error the service stopped
  on (its kinds and codes), a crash (`service-crash.bin`, a 64-byte record mapped at start and written by the top-level exception
  filter with no call into the system: the code, and the module only when it is one of a fixed list of the app's, Windows',
  the GPU drivers', SteamVR's and the codecs' file names, else "a module not of the app's list"), a panic of the main thread, or
  that the cause is unknown; a panic of another thread is a fact beside it.
- **Builds**: a release build reports from `n4n0-app/`. A debug build reports nothing unless asked: `ORBITERS_DIAGNOSTICS_DEBUG=1`
  (to the app's environment, from `n4n0-app/debug/`), `ORBITERS_DIAGNOSTICS_API=<base>` (to a server under test, from
  `n4n0-app/override/`, never a credential).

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
