# My devices

## Private rollout

The desktop and the loopback test peer use device protocol 2.5. Nothing in this branch deploys or enables production.

1. Use server branch `b1222/devices-auto` at `22f78bd0`, based on `github/dev`. Deploy the device service and gate from that branch through the normal server release process with the gate still off. The test router fixture is for local use only. The contract is on `b1222/devices-auto` at `c9f0666` in the contracts repository.
2. Check the existing tables `N4N0DeviceMembers` (including `applied` and `marks`), `N4N0DeviceLogEntries`, `N4N0DeviceEnvelopes`, `N4N0DeviceItems` and `N4N0DevicePairings`. No server schema migration, data backfill, email setup or relay is required. Witness timestamps and removed public key IDs are added to the existing chain JSON. When an explicitly removed key outlives the log, its ID stays in the member's marks JSON. The app creates its own SQLite tables and triggers on first use.
3. On every API instance set `N4N0_DEVICES=allow`, `N4N0_DEVICES_ENV=production` and `N4N0_DEVICES_MEMBERS` to **only the verified numeric ID of the owner's production Orbiters account**. Get the value from the authenticated member record. A display name, a VRChat ID and the local fixture ID are all unsuitable. Leave the gate off until the ID is known. Restart the API processes with those values.
4. Requests in allow mode must carry `X-Orbiters-Devices: 2.5`, including the event stream. This keeps previously installed releases on the original 404 even for the listed account. The header only selects the protocol. Authentication, the allowlist and device key checks still apply. Verify that only the listed account on the new client receives a successful capability response, with environment `production`. An unlisted member gets the ordinary 404 before device storage. The app caches that answer for an hour, starts no device actor and hides My devices until a positive response.
5. Ship the client separately on both machines. macOS needs a build signed by the app's team for the device keystore. An unsigned test program cannot use the installed app's login keychain. Check that both machines sign in to the same Orbiters account and see each other under Settings → Accounts → My devices.

To roll back, set `N4N0_DEVICES=off`, clear `N4N0_DEVICES_MEMBERS` and restart **all** API processes, including existing event streams. Confirm capability returns 404. The client retires the device actor on a confirmed withdrawal. In a network outage a previously verified roster can authorize media and history for up to six minutes from its last verification. If reverting code, keep the gate off while restoring the previous server version. Preserve the member records and local libraries. This cannot recall downloaded data or end a VRChat session already given to another device.

## What happens on a device

A positive offer and an Orbiters sign-in enable sync by default. The old settings file wrote a disabled flag even where the person never had the option. The new `devices.automatic_sync` preference ignores that legacy flag. Turning off **Use my devices together** also leaves a local `settings.device-sync-off` file beside the settings. This preserves the choice even if a previous version rewrites the JSON and drops the new preference. Saving a deliberate switch back on clears the file. A settings read failure leaves sync off. The optional full local media copy and dismissal at VRChat remain separate choices.

The first device signs its initial log entry and seals the first key to itself. Two concurrent starts serialize under the member row lock. The losing client reads the winning log and asks to join. The event stream wakes a waiting device, with a fallback every 45 seconds. An unanswered offer expires without counting as a failed verification. Existing members process requests automatically using the commitments, opening, transcript, confirmation and signed log entry. A member sees a join notification with the location of Remove. Removal changes the group key, stops the link and blocks that device key from automatic enrollment. Reinstallation with a fresh key counts as a new device. The removal confirmation reminds the person to sign a lost computer out of Orbiters. The member API cannot revoke an individual Orbiters login by its sync key. Signing out the current browser or using administrator access to revoke every session would affect the wrong devices.

A server timestamp witnesses initial enrollment, appends and authenticated member log reads. If no member has checked in for 24 hours, a new key may start a fresh log. The server rechecks the deadline under lock. A legacy log gets a grace period from its first read. Old envelopes, pairings and mailbox contents go away. Local data survives. A returning member uses the same key to rejoin and retains queued writes. A revoked key stays excluded. Recovery cannot restore data lost with the last computer.

For VRChat the app asks a directly connected member for the same account after a missing or refused session. With no known account it requires a single unambiguous account advertised by the connected members. A session borrowed from another app is never automatically given away. Sealed grants, version checks, fresh membership checks, final revocation checks and the receiving client's verification still apply. The sign-in card says which device is supplying it. Sign out here blocks another automatic sign-in, even across a sync toggle or a new log, until a deliberate sign-in. The device row can stop sharing sign-in with a particular device.

## Data paths

The existing encrypted mailbox carries device and addressing information, media index counters and the existing small cross-device items. The iroh endpoint runs with relays off. Direct reachability requires an available LAN or other reachable address. Firewalls and NAT can prevent a connection. Media, history and session handovers wait for a direct path.

Each member now gets its own connection attempt on admission or a new address. A failed attempt used to wait for the account actor’s five-minute retry. The link retries independently after 2 seconds, then 4, doubling to a maximum of five minutes. A connection closing starts a fresh attempt. A busy gallery cannot postpone the periodic roster check. On macOS a failed connection with a private peer address gets a Network.framework path check. The path says nothing while macOS' question is still unanswered, so an empty multicast datagram to the discard port is tried too: macOS refuses it (`EHOSTUNREACH`) both before an answer and after a no. Either shows the System Settings instructions and is asked again every 2 seconds; once it clears, every waiting connection is dialled at once. No media goes into the check. A working direct connection needs no warning.

The first authorization lasts only for the time left since the roster read began. Previously a read that began before the media holder existed was discarded. An unavailable holder now signals that it is busy and sends no file. An interrupted Open or Keep waits for a direct path, frees its download slot and resumes automatically unless cancelled. Index failures record a fixed reason and attempt count without peer-supplied text.

The local index changes immediately. After its first nonempty publication the newest pending head is advertised at most once per ten seconds. Startup writes use two batches of up to three per regular turn, spaced five seconds apart when draining a backlog. Addresses and media hints can pass unsequenced inventory. Viewing tiles and transfer progress does not request another server sync. This limits bursts. The exact reason for the earlier production refusals was not available.

Photos & captures uses the gallery scan for photos, whole 3D capture bundles and MP4 recordings. It exchanges incremental indexes, gets JPEG thumbnails for visible tiles and fetches the original on click. The tile shows progress and its menu can stop the fetch. Offline devices retain their last known index and cached thumbnails. Previously fetched files remain subject to the existing cache and Keep rules. No personal media bytes, thumbnail or media index crosses the Orbiters backend. The optional full copy still checks free space first.

A background scanner first publishes unchanged files using verified hashes. At low priority it reads new photos and 3D captures newest first, publishing up to 16 photos or one capture per batch. New MP4s follow, one at a time, newest first. All new hashing pauses while VRChat runs. It checks for shutdown or a running VRChat between 1 MiB reads. A new recording becomes visible once its full BLAKE3 hash is known. A provisional ID would break the check that the thumbnail, resumable transfer and final bytes all belong to the same file. The index, thumbnails, downloads and shutdown can proceed during a long scan.

The gallery counts distinct remote items after omitting originals already in this computer’s scan. The viewer shows an available holder for photos and captures and uses the original recording filename as a display title only. The video length comes from recording metadata, in rounded seconds. The version 1 index page and sealed rows can carry a trailing little-endian 32-bit length for each video in order. Old readers ignore it, old records without the field still work and zero means unknown. No database or server migration is needed.

The direct link accepts a recording up to 1 TiB, subject to the advertised size and available disk space. Open moves the verified download to the app's temporary cache without staging another full copy. A resumed transfer reserves the missing bytes plus the usual safety margin. Even a recording larger than the normal 4 GiB cache remains temporary. The newest download and every video opened during this device session are protected from cache cleanup. Reopening an existing copy also protects it. Cancelling a download discards its unfinished file, including the current part of a 3D capture. A pause or temporary disconnection keeps it for resumption. An hourly sweep and a startup check discard idle partials after 24 hours. Old files are checked before removal and cleanup pauses during VRChat. The gallery distinguishes temporary playback from **Keep on this device**, which saves a copy under `Documents/Orbiters/From my devices/<computer>`. Keeping on another volume can require room on both disks.

### History records

The direct-only `history.changes` RPC is limited to 512 KiB per reply. Both peers must be active in the same VRChat account in addition to belonging to the same signed Orbiters roster. Only the local process chooses the SQLite path. Per-key snapshots with a sequence, revision and deletion marker are recorded transactionally in the account's history database. The receiver commits each page with the sender's generation and cursor. A fresh generation starts at the beginning. An imported change is forwarded to other peers, with duplicate versions ignored. Higher revisions win, then deletion, then a deterministic value comparison. Concurrent edits of one row do not retain both variants.

A new record type from a later version goes into `device_deferred` with its key, value or deletion, and revision, in the same transaction as the cursor. Known records continue. When a version that understands the type opens this database, it replays those records through the same conflict checks before forwarding them. The work queue rotates between peers after 64 pages and continues while more pages are available and the roster lease remains valid. During a game it waits 100 ms between requests and leaves the next batch for the next turn.

The assistant reads all four stored sources for the current VRChat account, including VRCX, VRCX-0 and VRCNext on a computer without those tools. History combines the account’s stored visits and plays with the local timeline on screen. Changing accounts drops that view. Social uses the account’s stored locations, videos and presence intervals. Group discovery already reads encounters directly from the store. Public avatar details from a local import remain available after uninstalling its recorder. A synchronized record of wearing an avatar supplies no proof that the avatar is public.

| Source | Shared | Identity and limits |
|---|---|---|
| History store v7, users | VRChat ID, name, note, bio, last online and update time | VRChat ID replaces the machine's integer user index on the wire. |
| stays, met, watched, worn | World visits and instances, encounters, video plays, avatars worn | Recorder, time and world, person, URL or avatar. The history reader combines near duplicates across recorders as before. |
| sessions, members, unknown, observed, places | Online intervals, friendship and observation periods, gaps, friend locations and time together | Existing compound keys, using VRChat IDs for people. SQL deletions become tombstones even offline. |
| visited-worlds.json | World names, visit times and latest known instance at a visit | World and second. Local log offsets, run files and the current room remain local. |
| video-history.json | HTTP(S) link, title, channel, first and last play, play count, last world | Canonical URL. Summaries take the earliest first play, latest last play and greater count. This avoids counting replayed snapshots twice but can undercount independent offline plays. |
| Account social JSON | Names, places, videos seen together, boops and alerts | Person plus location/time, canonical link/time or notification ID. Local caps and duplicate checks apply. |

The original MP4 is copied without its local editing notes, favorites or player sidecars. It is identified as a video before its playback duration is known.

The two computer-wide JSON histories are included only on a single-profile machine. They have no reliable per-event account attribution on a multi-profile computer. Their watcher reads changed files on a worker and applies incoming records through the normal local writers. A trimmed JSON cache or removed file is not a request to delete an event on every device. The JSON summaries are additive and do not provide per-event delete operations. Account-specific SQLite history still syncs on multi-profile machines.

Excluded from this stream are private conversations and invite bodies or attachments, pending requests, unread and mute state, bookmark lists, favorite lists, automation rules and actions, avatar blobs, discovery look counts, local paths and import checkpoints. These either have separate delivery mechanisms, change actions or preferences, or are local cache and process state. Existing notification and dismissal sync is unchanged.

### Protecting and restoring history

Before adding its first triggers to a live account database, the app checks for eight times the combined database and WAL size plus 64 MiB of free space. This allows for the backup, indexes, change rows and temporary WAL growth. Under the install and SQLite writer locks it removes only this store’s interrupted backup files, uses SQLite’s `VACUUM INTO`, checks the copy with `PRAGMA quick_check`, flushes it to disk and renames it beside the original. Until the first transaction creating `device_changes` commits, a retry replaces the backup with a fresh one. An installed store keeps its existing backup. Unknown or insufficient free space stops first setup. The backup is local and contains private history.

1. Turn off device sync, close N4N0 and its background processes on the affected computer and keep the other computers disconnected while checking the result.
2. In the app configuration folder, find the matching `social/history-<hash>.sqlite3`. Move the live file and any matching `.sqlite3-wal` and `.sqlite3-shm` files together to a private recovery folder. Leave `history-<hash>.device-watermark` in place.
3. **Copy** `history-<hash>.before-device-sync` to `history-<hash>.sqlite3`. Keep the backup intact. Open N4N0 offline and check the account and history before turning sync back on. Reconnecting merges the other computers' records again, including later deletions. This restores one computer's SQLite file only.

The watermark stores the last published sequence, generation and a random checkpoint outside the database. A mismatched checkpoint or a requester ahead of the highest local sequence restarts the stream with a fresh generation. Startup compares the definitions of the 39 history triggers and the social cache tracking trigger and reconciles the affected tables if any are missing or altered. This catches inserts, updates and deletions missed during the gap. A device row under Settings → Accounts shows the latest successful history pull in UTC or the current problem. Diagnostics use error categories and omit record contents.

The local VRCX and VRCNext mirrors can correct their own rows, even after an unchanged copy comes back from a peer. They cannot delete or shorten peer intervals in `sessions`, `members`, `unknown` or `observed`. For databases first synced by an older build without source tracking, existing intervals are protected conservatively. A deliberate SQL deletion still propagates. The other imports upsert history. Local JSON limits do not emit deletions.

Friend locations are sorted before combining adjacent observations of the same instance and applying the display limit. The earlier start and any shared time are kept. A gap longer than four hours, or going somewhere else and coming back, starts a new visit. The rolling social cache and its change rows retain the newest 60 place observations per person. Trimming this cache emits no deletions. The full SQL `places` history and deletion markers remain available to peers returning after an absence. Alerts for one friend with identical text within three minutes appear once, including duplicate entries already on disk.

## Making a 3D view on another computer

The feature runs inside My devices. It requires the same positive offer, sign-in, verified membership, generation and six-minute lease as media. Both ends check the direct path again after every call. Neither a capture nor a request, progress, speed or result goes into the mailbox. The only new link kind is `capture.reconstruct` (0x0500). An older app answers Unknown. The two apps must currently report the same version because the training defaults are compiled into the worker. After changing those defaults, use matching builds on both machines.

### Window and VR controls

Use `Snapshot.devices.reconstruction` (an optional `orbiters_device_reconstruct::Snapshot`). Hide the offer when it is absent. Use the existing device command with the current generation and `devices::Action::Reconstruct(command)`. Device values below are the IDs in `devices.devices`. Resolve their names locally. No peer supplies a local path.

| Command | Effect |
|---|---|
| `Estimate(dir)` | For a saved capture in this library with no finished view, ask for a comparison. The answer is in `offers`, one for each capture. No job starts. |
| `Make { dir, target, wait }` | The person pressed Make. Use `Target::Automatic`, `Target::Device(id)` or `Target::Here`. Default to `wait: false`. Use this **instead of** adding that capture to the local queue too. A running, queued or finished local reconstruction has priority. Keep the existing local Now and After VR controls for their explicit scheduling choices. |
| `MakeBackground { dir, target, wait }` | For a start without a press, including automatic scheduling after capture. Wait for VRChat to close here before hashing or transferring. |
| `Stop(dir)` | Cancel a request, including while waiting for a connection. After a fallback the ordinary queue owns Stop. The serving computer can stop its incoming job too. |
| `Dismiss(dir)` | Clear the terminal row and the capture's refusal. No files change. |

- `computers` contains directly reachable devices. While a job or the choice is open, small status reads run every three seconds. Estimate opens a 60-second interest period. Repeat it if the choice stays open longer. Dismiss closes it. At idle, peers check every five minutes and skip checks during play and capture. The view changes only when values change. A missing device is offline: a path that is found or lost changes the list at once. A computer that a job has just lost keeps `refusal` Offline until it answers a status read again, so it is not offered. `refusal` explains why one cannot take a new job. `capacity` gives the graphics class, measured milliseconds per thousand iterations if known, queue count including the active run, game, permission during play, battery, capture and off flags. The speed sample comes from the last successful unpaced run on the discrete GPU **on that computer**. A result returned by another computer does not train this estimate.
- `offers` keeps the latest comparison of each capture (32 at most), and `refusals` why a command about a capture was not taken, until it is asked for again: `make` tells a refused Make from a comparison that failed. Find both by `dir` (`Snapshot::offer`, `Snapshot::refusal`). An offer's `here_seconds` and each `choices[].seconds` estimate time to completion. The remote estimate includes `transfer_seconds`. When `here_after` is Playing or Busy, count `here_seconds` from the end of that hold and prefer a free helper. If `transfer_after` is set, count the remote time from when the sender can transfer again. Both fields are optional and default to None. A free local machine wins a tie. When it wins, `fastest` is absent. Estimate the number of steps from the worker's usual 100 per keyframe with limits of 3,000 and 30,000. The first estimate tests the link with a 512 KiB direct reply. Actual transfers update that measurement. It expires after ten minutes. During play here the offer describes a press now. It leaves `transfer_after` empty and caps the measured speed at 10 MiB/s. A recording sets `transfer_after` to Busy. During play or recording, opening a choice uses file lengths, skips probes and reuse checks, and assumes 10 MiB/s without a measurement. A comparison reads the capture whole once and again only when the name, length or time of a file in it changed, one capture at a time. Asking again while one runs changes nothing. Make always reads it anew. The estimate counts input bytes unless the peer recognizes the frame records, plus a rough 128 MiB for the first and final output together. Each queued local job adds the estimated cost of 3,000 steps. These guesses cannot predict headset use, unusually large outputs, a memory-limited adapter or how long a pause will last.
- `jobs` uses the local capture folder on the asking computer. An `incoming` job uses a temporary folder on the worker and names the asking device. Match it to the ordinary queue by folder. Never offer gallery actions on that private folder. A reason names its own computer: `NoSpace` and `Disk` are the other one's, `NoSpaceHere` and `DiskHere` this one's, and `Unusable` a capture that cannot be sent at all (damaged or beyond the limits). States are Preparing, Sending, Queued, Running, Paused, Returning, Waiting(reason), Local(optional reason), Finished, Stopped and Failed(reason). `progress` is in thousandths. `sent` counts input payload bytes transferred, excluding local reuse. `received` includes the first picture. `first` means the early 3D view is available. The final result takes precedence. The snapshot's `error` covers only what belongs to no capture: a kept request that cannot be read.
- Patch `devices.accept_reconstruction` (default true) through the ordinary settings flow to offer this computer. `devices.accept_during_play` defaults to false. Even with it enabled the computer's After VRChat setting, capture priority and GPU protection still apply. New work requires an idle queue and external power. When play begins the existing worker pause and checkpoint path applies. That switch applies only to helping.
- A press on Automatic or a named computer lets the asking computer work during VRChat. All those jobs share one 10 MiB/s payload budget for uploads, first pictures and finished views combined. Transfers and hashes use low-priority threads with reads up to 128 KiB during play. Hashes check for holds on each read and pause periodically to limit disk use. The same limits hold on a helper that is in a game itself, for what it takes, reads and sends back. Outside play the ordinary link upload cap applies (currently 40 MiB/s). A recovered request resumes as background work. Recording a video or taking another capture holds file work through saving on either computer. Both ends check between chunks for transfers, copies and hashes, including early and final views.

### What the person sees

`made_on.rs` reads all of it from the snapshot: where the next 3D view goes (`where_made`), the one line and its other ways (`plan`), a run elsewhere (`away`, `run_of`), why one came back (`came_home`), and for whom this computer works (`lent`). `controller/make_where.rs` moves a capture between this computer's line and another's, the latest press winning. Without device sync, or a computer that can take one, none of it shows.

A 3D view goes elsewhere by itself (`MakeBackground`) only when that saves a quarter of the time and ten seconds, or when this computer is taken. Beside a game nothing goes by itself: the card after a capture asks, and a press sends it (`Make`). The list of computers stands still during a game, so each capture taken in one looks at them again: one switched on, or free, since the game started is offered. "Reconstruct again" always stays on this computer. A computer that runs another version of Orbiters - N4N0, or an app too old to know the request, is never offered; Settings, My devices says so under the two switches, as it does of one where they are off. Pictures of every state, on made-up captures: `--screenshot <folder> --only made-on`, `--only devices-3d --height 1500`, and the cards in `--only explorer`.

A 3D view that comes back from another computer (refused, failed, stopped there, out of reach) is made here at once outside VR and games. In VR it waits until the person leaves VR, and beside a game on a screen until the game is closed, whatever `reconstruct_while_playing` says: it went there so that the game keeps its FPS. The sentence on the capture says when. Only "Now" pressed on this computer lets it work during play (`make_here_instead` in `controller/make_when.rs`). "It is made here instead" stays only while that is so: stopped or failed here since, the sentence says that it was not made.

What a finished view still needs for a share (`--prepare-upload`) runs on the graphics card too, so for a view made on another computer it waits for the end of VR and of the game, or for a minute without the headset (`preparing_waits` in `controller/reconstruct_ctl.rs`). A view made here is prepared beside VRChat in VR, paced by SteamVR's frame timing, so that sharing it right after the capture is quick. A share pressed during a game prepares at once in both cases. The card, the buttons under VRChat's camera and the window's share buttons say that it may cost some FPS.

A press about a 3D view goes to the running link, and the link's news into the view, past the account's thread (`devices_command`, `devices_reconstruction_shown`): a request to Orbiters may keep that thread for 90 seconds.

### Handoff and return

The requester seals its intent with this device's at-rest key before offering anything. A fresh random ID, a content digest covering files and resolved settings, the authenticated endpoint and the app version identify the work. The worker pulls only the frame records (including poses), referenced colour and depth frames, and skeleton poses when needed for wearer removal or portraits. It gets the band mask flag, face training choice, wearer choice and initial eye height. The dataset builds the pixel masks. The worker creates a minimal local session manifest. The original manifest, world and notes, audio, video, OSC logs, edits, checkpoints and unrelated files stay behind.

Both directions use canonical lists in pages of 256 files and reads of at most 768 KiB by index and offset. A piece is about what the line brought in the last second, from 16 KiB, so that a slow line works slowly instead of running into the five seconds an answer has. A peer can read only the files offered to it for this request. All names must match the format of that part, including exact numeric frame names. Inputs are limited to 50,000 entries and 64 GiB, each result to 2 GiB. Free space must cover missing bytes, rounding, and a reserve of 2 GiB on the worker or 256 MiB at home. The first matching media copy supplies individual files only after hash checks. The lookup remembers the frame hash with its path, length, modification time and file identity. A damaged partial is downloaded anew once. Interrupted files continue at their recorded lengths. A final BLAKE3 check covers every file before use.

The remote queue works in an isolated folder under the device's link data. The requester polls progress about three times a second and fetches the first PLY, sky if present and description while training continues. It checks the original directory identity, current training inputs and local queue again before installation. It moves the prepared directory beside the frame files with a no-replace rename. The report retains the adapter and includes `made_on` (device ID), `computer` when known, `remote_job` and `input_hash`. Windows refuses to move or remove a folder while another program (an antivirus scan, a worker on its way out) has a file of it open: those are tried again for a second or two. The library refresh, preview, storage count, sharing state, upload preparation and completion notice follow the local path. Returning work never creates a deleted capture or replaces a finished view. A verified device is trusted to run the requested computation. Hashes and job IDs check transport integrity and attribution, not the mathematical correctness of a GPU's output.

The requester retries after a break in contact and gives up when a second failure comes two seconds or more after the first with nothing gained in between. Only progress restarts that allowance: bytes that arrived on either side, training that advanced, or ten seconds of training without a cut. An answer alone does not. A file that cannot be read on the sending computer is no lost line: the job ends at once with that reason, `Failed(Changed)` when the file is gone or has another length. After a restart it allows 30 seconds for a first path and compares the two running app versions. It polls through slow hashes and installation. Signing out or switching off sync returns ordinary requests to the local queue. A shutdown saves their intent for recovery.

Only Offline, Busy, Playing, Battery and Update keep a Wait request open. A worker gets one retry with the verified inputs. Stopping on the requester cancels the job. Stopping on the helper ends that key, including after a helper restart. The requester falls back locally by default. With Wait it shows `Failed(Stopped)` and the window can offer `Make` with `Target::Here`. A deleted or superseded capture never starts a replacement job. Failures stay visible until dismissed or retried.

A helper gives its own jobs priority and pauses borrowed work on battery. It inhibits system sleep only while running borrowed work. The display can sleep normally. Losing the direct path stops data exchange. An admitted worker can train for up to ten minutes since last contact while still on the roster. Starting the same job renews contact. On timeout it leaves a checkpoint. Staging cleanup runs at startup, after jobs and hourly. It skips active work, removes abandoned folders after a day and evicts the oldest first over the smaller of 20 GiB and one tenth of free space. The newest one stays through that day while 4 GiB are free, however large, so that a cut late in a large transfer loses nothing. It goes when another job needs the room. Folders whose removal was cut off go too, and receipts and unreadable requests after 30 days.

### Standalone test program

Build `cargo build -p orbiters-device-reconstruct --example remote_3d`. Use the example from the debug target's examples folder (with `.exe` on Windows). Use temporary, unreconstructed copies only. The sender writes the returned view into the supplied copy. The stand-in produces synthetic output, not a reconstruction to keep.

1. Run `remote_3d loopback` for two real direct endpoints and a synthetic capture on one machine. For a real worker use `remote_3d loopback "<capture copy>" "<path to orbiters-reconstruct>"`.
2. On two computers on a private IPv4 LAN, start `remote_3d serve` or `remote_3d serve "<path to orbiters-reconstruct.exe>"` on the computer with the graphics card. On the other run `remote_3d send "<capture copy>"`. Paste the one-use code from the first console into the second console's standard input. Keep it private. It authorizes this pair of disposable endpoints. Use the same build on both sides. Local discovery uses mDNS and requires local network access. The program has no Orbiters login, relay, production keys or desktop queue.
3. The helper prints what it is waiting for. Both sides report progress and a breakdown of input transfer, worker startup, training, return and total time. The sender samples the reported phases. The helper measures from first seeing the request to its acknowledgement, with the first worker progress marking the end of startup. Press Ctrl-C to stop and clean up. Check the returned report, PLY and preview in the copy. A real worker needs its normal supporting files. Both endpoints stop after the job or the demo timeout. The example never launches the desktop.

### The whole way in the app, by hand

`a_real_capture_is_made_on_the_other_computer` (`controller/devices_link_tests.rs`, ignored) runs two of the app's controllers in one process, joined through the in-memory reference server, with the link on loopback and the real worker on the graphics card: made there and back whole, the line cut twice, stopped here, stopped there. Copy the desktop's test program into a folder with `orbiters-reconstruct` beside it, set `ORBITERS_REAL_CAPTURE` to a capture without a 3D view (it is copied, never written) and run it with `a_real_capture --ignored --nocapture`.

### Engine checks

Run `cargo test -p orbiters-device-reconstruct -- --test-threads=3`. These checks use temporary directories, direct loopback links and a stand-in queue.

| Rule | Evidence in the package tests |
|---|---|
| 1. Availability | `refusal_and_space_checked_before_frame_bytes` covers the switch, queue, battery and play. `automatic_counts_both_transfers_and_measured_training` reads the speed. |
| 2. Capture | `only_the_training_choices_travel`, `resume_only_missing_bytes_and_reject_corrupt_input` and `copies_are_reused_by_content_and_play_pauses_the_job` check settings, hashes, resume and zero input payload on reuse. |
| 3. Queue | `direct_round_trip` checks the origin, progress and early view. The copy test checks pause and resume. `stop_waits_for_neither_the_gpu_nor_reconnection` checks cancellation. |
| 4. Return | `direct_round_trip` checks the report, preview, held-out render and publication calls. `stale_deleted_and_changed_inputs_never_publish` checks deletion, replacement, edits and local results. |
| 5. Recovery | `crash_recovery` exits the process and restarts it. `disconnected_at_each_stage` cuts and reconnects the transport. Both cover request, partial input, training, first view, completed work, partial result and installation. `old_peer_falls_back`, `updates_and_worker_death_come_home`, `direct_link_drops_during_training` and `waiting_survives_revocation_and_restart` check the two recovery policies. |
| 5b. Bad lines and leftovers | `lines::a1_*` cover a line of 120 KB/s, one that brings nothing, answers without progress and a frame that is gone. `lines::b1_*` the limits on a playing helper. `lines::b3_*`, `c3_*` and `c4_*` the cleanup, `c1_*` whose disk it was, `c2_*` the comparisons of an open page, `a_computer_out_of_reach_is_not_offered` the list. |
| 6. Automatic | `automatic_counts_both_transfers_and_measured_training` exercises the probe, slow link, local tie and remote win. |
| 7. Access | `expired_lease_current_account_and_roster_are_independent` checks each gate. `hostile_paths_sizes_offsets_and_substituted_replies` checks names, lengths, ranges, job identity and first-view substitution. |

On the starting revision `c0cdf4322`, `cargo test -p orbiters-device-reconstruct direct_round_trip` reported `error: package ID specification 'orbiters-device-reconstruct' did not match any packages`. The first run of the changed-input test exposed `Local(Some(Changed))` instead of `Failed(Changed)`. A stale job now ends without starting a local replacement.

`rejects_a_well_formed_result_from_another_job` initially got `Finished` instead of `Local(Some(Invalid))`. The worker now writes the job ID and input hash into both descriptions before hashing them. The requester checks them before installation. All 17 tests passed on 2026-12-24 in 30.46 seconds.

Sandbox, not the headset. Before the review added upload pacing, on an Apple silicon Mac, one separate run of `direct_round_trip -- --nocapture` took 1.355 seconds including a one-second stand-in. The payload calls took 24.04 ms for 4,198,912 input bytes and 45.70 ms for 3,110,713 early and final output bytes. Other RPC body bytes across both endpoints totalled 3,166 (0.043% of payload). This excludes transport framing, connection setup and the optional speed probe. In `remote_3d loopback` with 33,559,040 input bytes, the early view became available at 1.017 seconds and installation finished at 1.992 seconds. Neither measurement predicts performance between computers or with a real GPU worker.

### Review checks on 2026-12-24

The [review log](../ledger/2026-12-24-0453.md) records the failing checks. Run `cargo test -p orbiters-desktop --bin orbiters-desktop review_remote_3d -- --test-threads=1` for the desktop queue regressions. The package tests include two authenticated endpoints, two interruptions of the service lifetime, a simulated ten minutes of silence, sleep guard lifetime, slow publication, both ends holding transfers, free space and reuse with replacement at the same path and time.

Sandbox, not the headset. After adding upload pacing, a separate direct round trip took 1.730 seconds with a stand-in. Payload calls took 156.85 ms for 4,198,912 input bytes and 120.51 ms for 3,110,713 returned bytes. Other RPC body bytes totalled 3,693. Two separate processes on the same Mac discovered each other by mDNS. The sender saw a first view at 1.838 seconds and completion at 3.239 seconds with 33,559,040 input bytes. The helper measured 1.352 seconds receiving, under 1 ms starting the stand-in, 1.270 seconds training and 0.873 seconds returning and waiting for acknowledgement. The clocks start and finish at different points. Ctrl-C exited successfully while waiting for a sender and during a loopback transfer.

## Unity projects

Project sharing uses the same positive server offer, signed-in member, signed roster and six-minute verification lease as photos. The separate `devices.share_projects` setting defaults to on. Turning off that setting, retiring the actor or signing out stops the worker and disables the handler. Neither catalogue hints nor project data enter the device mailbox. The direct-only `projects.read` RPC (0x0400) serves a catalogue digest, pages of 32 cards, pages of 256 manifest entries, and at most 768 KiB of file ranges per reply. Both ends check the direct path, membership, account, game state and lease. An unsupported request gets the link's ordinary unknown-kind reply. A peer can only request a published revision and file numbers within it.

A device lists gallery projects and the page's cached discoveries, excluding explicit removals and projects blocked by the Unity trial rules. Hidden is a display preference. **Hidden projects are shared too.** A verified member can read the entire published project, including private assets, source, settings and embedded dependencies. A device that can supply a followed project can also supply code that Unity may run on opening. Use Remove for a lost device. The setting does not recall a copy.

The device keeps a random project identifier and local folder identity in its own sealed data. A match uses the folder index, volume UUID where available, creation time and the Unity product GUID where present. Renaming a folder on the same volume retains the association. A different product GUID makes a separate project. Matching names, Unity identifiers, or identical bytes alone do not link projects. Known remote cards survive a disconnection. A card contains a name, kind, Unity version, hidden flag, last file change in Unix seconds, transfer bytes and optionally a small base64 JPEG from an existing picture. Covers have a 12 KiB JPEG limit and a 512 KiB encoded budget per local catalogue. The catalogue limit is 4,096 cards and 4 MiB per device. The cover cache checks the picture's file stamp before decoding again.

### Window contract

`devices::Status.projects` carries an optional `orbiters_project_sync::Snapshot`. Its `projects` rows use `Key { device, id }`. Match the device to `Status.devices` for its display name. Render peer text as text. Never interpret it as a local path. `destination` and `conflict` are locally chosen paths. `item` can name a refused relative file or package. Keep it out of logs. The snapshot's `holders` maps each project id to device ids known to have a copy. The `excluded` flags (`git`, `user_settings`, `logs`, `node_modules`) report what the sender found before Get. These stay on that machine. `error` on the snapshot applies to the worker. `gallery_generation` changes after registration and restoration, including retained projects with an error.

`Snapshot.local` maps each project held here to its latest gallery path. `keepers` maps a project id to the elected device id when someone keeps its packages up to date. On each row, `paused_by` lists the device ids that stopped a pair. `error_device` identifies the device reporting the error. `files` excludes directories. `bytes` is payload length. The space check uses `required_bytes` and `free_bytes` on this machine, including allocation rounding and the reserve in the requirement. A list can estimate this before Get from the sender's allocation totals. The receiver recalculates it from verified entries and local partial files before staging. Missing readings mean unknown.

A row with `requested` is still trying to get the project. Offer Stop even when its destination is absent and it reports UnityOpen, Busy or Changed. Keep the requested row in view when several computers list the same project. `waiting_for` names a computer that must finish a choice or supply the selected version. `restore_on` identifies where the restore question is open. `choice_ended` identifies the device for a cancelled or outdated choice. A stopped pair, Keep Both on the other end or removal from the roster ends a pending choice. Other pairs continue while a selected download waits. The worker binds queued answers to the `question_revision` in the snapshot at enqueue time. A different save requires another decision.

After a device rejoins with fresh app data, `matching` offers unpaired local folders whose entire portable revision matches this card. `Reconnect(key, path)` verifies the selected folder and the sender's Get pages again before associating the existing files. It sends a normal Get receipt. If the proposed match changes, the offer and request clear together. The engine never associates a project automatically by appearance or hash.

Send `devices::Action::Projects(Command)` with the current device generation. Reading the list never asks for a copy. `Get(key)` starts or resumes one in the application's documents root under Unity, using an unused name. A completed copy follows both ways. An explicit Get can start again after a lost original or copy. Its receipt clears a stop due to loss on the serving machine. A manual stop still applies. Missing staging is forgotten, while a different object at the same path is refused. `Stop(key)` keeps partial files. `Follow(key, false)` pauses a pair. `Follow(key, true)` resumes. A stopped peer also has to allow following. `KeepBoth(key)` acknowledges a conflict and leaves independent copies with following off. `BringBack(key)` tries the newest retained version that has not already been brought back, then the newest again when all have been used. Show `recovered` and `retained_files_only` together. Only a complete recovered project enters the gallery. `recovery_error` belongs to this row and does not cancel later commands. `Dismiss(key)` clears the recovery or SavedBeside notice, recovered path and ended-choice notice. It leaves files and following untouched.

| State or reason | Meaning and action |
|---|---|
| Available, Waiting | Only listed, or requested and waiting for a direct holder. Check `online` separately. |
| Copying, Restoring | Bytes placed out of total bytes, including locally reused files. Then the listed copy's packages are checked. |
| BringingBack | Show `bytes` out of `total` while reconstructing the retained copy. An initial zero total means preparation. Disable Bring Back on every row for that project. Further presses during that operation have no effect. |
| Following, Stopped | Automatic following is enabled, or either device paused it. |
| Confirm | Show the counts of removed and replaced files and the original file count. `assets`, `settings` and `packages` each carry a separate `Counts { removed, replaced, files }`. The top-level counts cover the full project. `Approve(key, revision)` accepts only this change against the same local revision. Stop declines. |
| RestoreChoice | This computer's application data predates its own previously seen edits. `TakeCurrent(key)` takes the peer's version. `PublishRestored(key)` makes this computer's version a new edit. No automatic overwrite. |
| Busy | A file or parent folder refused the access needed for a move. The worker retries. |
| SavedBeside | A concurrent save blocked a rollback. A visible sibling with a saved suffix holds the new work. Following retries automatically. Show the notice from `recovery_error` even after following resumes. |
| Conflict | The peer revision was received beside this project. Offer `UseLocal(key)`, `UseRemote(key)` naming the other device, and `KeepBoth(key)`. |
| PackageConflict | The other device changed a localized package or its reference. Show the package name in `item`. On the completed sibling this appears in `conflict_reason` alongside the ordinary Conflict state. The paired device sees Error(PackageConflict) with `waiting_for` set to the computer that needs to choose. |
| Missing | The folder or listing disappeared. Following stops. Other machines keep their copies. |
| UnityOpen, Changed | Close Unity or allow writes to settle. The worker checks again. |
| Name, Collision, Link | A name cannot travel, two names coincide after normalization or case folding, or a redirect was found. Correct the source before retrying. |
| Package | A referenced package, package archive or manifest is incomplete or unsafe to move. Check the named item. |
| Registration, Restore | A copy was retained at the displayed path. Retry Get after fixing gallery storage or missing locked dependencies. |
| UnsupportedVolume | Receiving requires stable file numbers. Use APFS or HFS on Mac, NTFS or ReFS on Windows. A FAT or exFAT source can still publish. |
| SizeUnknown, SpaceUnknown, NoSpace | No known complete size, no disk reading, or too little free space. A new copy cannot begin. |
| TooLarge, Invalid | A size, count, layout or hash failed validation. Nothing is published from staging. |
| Disk, Recovery, BackupFull | Local storage failed, a journal object could not be identified, or preserving another revision would exceed the retention budget. Keep the existing folders. |
| Offline, Paused, Update | Wait for a verified direct path, the end of VRChat or a compatible peer. Older peers without the RPC are skipped. |

### Copy and recovery

A single process sample per worker turn includes batch Unity. The worker checks Unity's lock file at each access. A per-project package lock coordinates VPM, scans and installation. Unix locks an open directory handle. Windows opens the lock file with zero sharing and reuses an unlocked file after a crash. Closing the handle releases either lock. An unfinished `.orbiters-plan-*` directory prevents publishing an intermediate tree. The plan directory never travels. The host supplies `keeps(path, shown)` using the updater's per-project choices. When several devices report true, the lowest encoded device id wins. Check `Controller::may_update_packages(path)` in the desktop service before handing a project to an unattended updater. It asks the current actor's `Exchange::may_update_packages(path)`. A separate updater process must obtain that decision from the service that owns the link. A newer revision in transit, a pending decision or another keeper can defer it. Manual changes use the project lock regardless of keeper.

The worker checks the catalogue head about every 12 seconds and scans about once per minute while another member is reachable. Folder notifications skip quiet trees, with a half-hour safety scan and ordinary polling for unsupported volumes or outside dependencies. The background file walk uses Duplicate's exclusions and package localization without changing the product GUID. It refuses links and junctions in the payload. Finder metadata, AppleDouble sidecars, Spotlight and trash folders, Thumbs.db, desktop.ini and similar system entries stay local. System files leave with a removed directory. A directory containing only system files scans like an empty directory, so opening an empty folder in Finder leaves the revision unchanged. Directories with only excluded children stay local. A Git checkout can keep a directory alive locally without reviving its removed files elsewhere. The receiver reuses an existing real directory and uses a private intermediate name to change the case of the directory itself. Declared outside packages travel as ordinary files inside the copy. A sealed cache pairs the original and travelling references from `manifest.json`, `packages-lock.json` and `vpm-manifest.json` for this project on this device. A transitive package stays transitive. The source machine translates incoming manifests back to its own references. Its outside package stays in place. Edits there follow to the embedded copy. If the other machine edits that embedded package, the machine with the outside reference receives a separate conflict project. It never writes to the outside source. Installed non-Unity registry and Git packages available from the package cache are included according to Duplicate's rules. An installed package travels as embedded with its actual files. The machine using a Git or registry lock keeps its original entry including the exact revision. An inbound edit to a package from Library makes a package conflict like an edit to an outside package. UTF-8 package lists may begin with a byte-order mark. Unity's own registry downloads are still Unity's responsibility. The gallery is updated before isolated VPM restoration. Only missing packages at locked versions can be added without replacing a working package or manifest.

The content revision covers sorted NFC relative names, directory entries, lengths, BLAKE3 hashes and executable and read-only flags. The scan caches hashes by file identity, length, nanosecond modification time and ctime or Windows ChangeTime, then repeats the walk and checks metadata. Limits are 500,000 entries, a 128 MiB encoded manifest, 1 TiB of file contents, 512 UTF-8 bytes per relative path, 255 per component and fewer than 260 UTF-16 units in the destination and staging paths. Windows names and case collisions are checked on both systems. The receiver checks the complete manifest before reserving space. A first copy or independent conflict project needs the full size. An update needs only new or changed files, their staging folders and any local versions of generated manifests. Each check includes allocation units and 1 GiB spare. Resume credits existing bytes.

The three package documents compare by parsed JSON, including sorted object keys. Formatting-only differences keep their spelling on each computer. Equal revisions join both histories by component-wise maximum without an installation or retained set.

Each project has a version vector with a counter per writing device. The device's highest number persists separately from the folder. An additional counter per writing copy distinguishes edits skipped when deleting a copy and getting an older one. The vector limit is 256 components. A stable local change advances that device's counter, even after undo or a branch switch. Receiving a revision adopts its vector. A vector at least as high in every component and higher in one supersedes the older one. Equal vectors with different bytes and incomparable vectors cause conflicts. A peer reporting a higher counter for this computer's own edits instead triggers the restore choice. While the question is open that card tells other devices to wait. Saves leave its counter unchanged. Either choice issues a number above those already observed. Wall clocks never select a revision. The devices keep a common manifest per pair for verification and page reuse.

A published id or claimed common hash never grants write authority. The serving worker records the authenticated peer after serving every page of an explicit Get in order and receiving the Get acknowledgement for that revision. A copy follows its source and other holders introduced through the existing group. A stranger claiming membership on its own card cannot write here. This records a protocol exchange. It cannot prove what another computer kept on disk. A peer already entitled to request Get can do so without the owner's intervention. Approval precedes staging when more than 200 files are removed, or when removals and replacements total more than 20 files and over a third of the files. The latter threshold applies independently to the whole project, Assets plus ProjectSettings, and Packages. These counts accumulate by distinct relative path until approval or 24 observed hours. Saving the same scene repeatedly contributes one file. A later removal changes its category. Directories and additions are outside these counts.

When one side changes, the receiver can reuse unchanged pages from the acknowledged revision. It validates the complete result by digest and requests missing bytes by file number and offset. Staging and retained files are private siblings on the same volume. Unchanged files stay in place with their original file IDs and modification times.

When both machines change a project while disconnected, **each keeps its own original name and work**. On reconnect each receives the other's complete revision under a free name ending in ` (conflict)` with a number if needed. A revision already kept beside this project can be reused across several peers. Keep Both leaves following off. Use Local makes the version here the next shared revision. Use Remote adopts the named peer's version here. The engine joins only the history shown for the chosen revision and histories whose content it can verify here, in the main folder or a kept copy. Another computer's unseen changes remain independent and can cause a new conflict. Following resumes across the group. The previous files remain in a conflict project or retained set. For a protected package, choosing the embedded version switches following to its existing sibling. The original project and outside checkout remain independent. Neither modification time nor connection order selects a winner. A missing project never supplies an empty revision.

While a question is open, a newer save can replace an untouched conflict copy through the same journal. The worker leaves a manually edited or separately shared copy alone. Several computers may refer to a single copy. If they diverge, the questions use separate folders. If they converge and diverge again, an untouched folder freed by that convergence can be reused. A pending question uses at most one copy per other computer. Independent projects kept after a decision stay separate.

The same history rule applies to Take Current and Publish Restored. Take Current commits the answer after verifying and installing the selected files. Publish Restored first keeps a copy of the newer project here. A restored folder has its own identity in the vector, so cancelling a choice cannot silently turn new local work into a predecessor of a remote revision. A save while a choice is in flight can reopen the conflict question. Decision markers in the vector identify work displaced by an answer, even when it arrives through another computer.

Interactive and batch-mode Unity both block publication and installation. Under the project's Unity lock, the worker verifies the local file set against the sealed common state. The cache is valid for unchanged files only at the same identity, size, modification time, change time and flags. Replacements and removals are hashed again at their moves. The worker preflights every affected object and its move parents. A sealed journal records no-replace renames. Ordinary replacements move out and in as adjacent operations. Directory flushes are batched. Old children leave before parents, new directories arrive before children, and the asset and its metadata commit in the same revision. A failed move or intervening edit triggers rollback under the lock. A new file occupying the old name moves to a free visible sibling. Windows retries sharing violations for about one second and uses write-through renames for both record and project. The service replays pending moves before controller startup using an authenticated OS-user recovery record. It skips heavy startup recovery during VRChat. The active worker retries when the game stops. Recovery needs no sign-in, project setting, link or verification lease. A substituted folder, unavailable disk or open Unity editor can still block recovery for that project. A pending project stays listed with Recovery so other devices wait without stopping. Recovery verifies volume UUID and file number for private folders and moves. It looks beside the original location for a renamed project. If all moves completed, subsequent edits take precedence over replaying the incoming bytes. After placement, Paused, UnityOpen, Changed, Offline, Busy and transient disk errors retry automatically. Other projects proceed independently.

As a last resort `Rescue(key)` puts the remaining retained and staged directories in a visible Recovered files folder and releases the pending journal. It clears stale recovery errors on all pairs and suppresses publication and file requests for the entire project. This applies to newly met computers and survives a rename or incomplete project settings. Only an explicit `Follow(key, true)` releases that block. These are loose files, possibly incomplete. Inspect them alongside the working folder. The worker refuses to move a substituted directory.

The retained set holds displaced files and the previous manifest for seven calendar days, with a combined 128 GiB budget. Daily visits count time away. A gap longer than 25 hours is credited after an hour observed across visits. A backward clock jump cancels unconfirmed credit. While enrolled, the newest set per project never ages out. The engine also protects every set displaced by an explicit decision indefinitely because it cannot prove that a second copy still survives. Forget records ordinary sets for expiry on the rejoined computer and leaves decision sets alone. Exceeding that budget stops new replacements. Bring Back needs room for a full project. It verifies retained bytes and reuses other bytes by hash from the current project or another retained set. If required content has disappeared, the retained files are copied to a visible sibling marked as files only. The original and retained sets remain intact.

Setup's remove-data inventory includes the link records and the updater's `kept-projects` and `kept-projects-done` lists and their side files. User projects, conflict copies, recovered files and retained project directories stay outside this inventory.

### Project verification

Development tests use temporary projects and stand-in device keys. No real Unity editor, production account, headset, physical Windows machine or real power interruption was involved. The interruption test starts a child process that exits without unwinding after the journal is saved and after each rename. The parent reloads the sealed record and verifies the previous payload, the complete replacement, local cache and nested Git history.

| Before the change | Observed result |
|---|---|
| Baseline at `51355f9de` | `cargo test -p orbiters-project-sync` reported that the package ID matched no packages. With an empty crate the first test failed with E0433, no `scan` module. |
| Initial journal replay | `interrupted_journal_recovers_after_each_rename` stopped at step 7 with Recovery after an excluded Git directory had already moved with Assets. Replay now recognizes the final identity. |
| Per-file regression on `927f67c7b` | `direct_project_lifecycle` failed the identity assertion for untouched package data after a scene edit. |
| First local package round trip | `three_rounds_preserve_local_references_case_and_replaced_directories` failed with Restore on the return trip. Exact dependency checks now include the outside package in the portable view. |
| Initial large loopback follow | The six-minute test lease expired with `Some(Paused)`. Local reuse was flushing each file twice. Sampling showed `File::sync_all` inside the copier. The project stage now flushes at verification, with a drive-wide barrier once per staged payload on macOS. |

Run `cargo test -p orbiters-project-sync --lib` for direct transfers in both directions, deletion and unplugged folders, hidden entries, restore errors and retries, conflict handling and Bring Back, no space, stop and resume, an older peer, lease expiry, hostile references and manifests, changes during hashing and a project lock held in a second process. For the long tests use `cargo test -p orbiters-project-sync --lib --no-run` and pass the printed executable to `python3 scripts/project-sync-bench.py <binary> <case>`. Run `maximum_project`, `hundred_thousand`, `large_loopback` and the macOS-only `ten_quiet_projects` one at a time. The wrapper checks free space, removes the temporary root on normal exit, failure or interruption and reports peak resident memory on macOS. The scanner test measured 5.24 seconds on the first scan and 2.29 seconds for a cached scan after one edit, with 117,227,520 bytes maximum resident size for the test process. Both scans held their results for comparison.

`interrupted_journal_recovers_after_each_rename` kills the child at step zero and every forward move, including a file becoming a directory and the reverse. `late_edit_rolls_back_even_after_a_kill_during_undo` edits a file after verification with the original identity, length and mtime, then exits at the rollback decision and each undo. `three_rounds_preserve_local_references_case_and_replaced_directories` exercises six alternating updates, NFC/NFD names, a case-only rename with its metadata, space for just a change, three manifests and a package conflict.

Debug runs of `large_loopback` used actual direct links on one Mac, 100,000 seven-byte files and the same small Unity fixture. The time to follow includes the sender scan and publication, manifest check, staging, local verification, install and registration. It excludes waiting for the scheduled poll. These numbers characterize these sandbox runs only. Other disk activity overlapped the original run.

| Measurement | Whole project at `927f67c7b` | Per-file journal at `35bd2f4fb` | Review fixes | Second review at `76c9a63d3` |
|---|---:|---:|---:|---:|
| Initial scan and publication | 20.77 s | 11.84 s | 11.84 s | 11.53 s |
| Get, 700,242 content bytes | 73.44 s | 43.98 s | 52.09 s | 38.70 s |
| Follow one seven-byte edit | 64.46 s | 7.89 s | 7.92 s | 8.65 s |
| Follow file bytes over link | 7 | 7 | 7 | 7 |
| Follow staged project bytes | 700,242 | 7 | 7 | 7 |
| Follow retained project bytes | 700,242 | 7 | 7 | 7 |
| Sealed metadata bytes written during follow, both devices | Unmeasured | 242,434 | 251,170 | 251,402 |
| Process time including setup and cleanup | 245.57 s | 83.86 s | 88.74 s | 73.77 s |
| Maximum resident size, bytes | 174,407,680 | 191,004,672 | 190,529,536 | 161,136,640 |
| Peak memory footprint, bytes | 147,063,576 | 110,723,912 | 96,518,936 | Unmeasured |

The sender accounted for 3.43 seconds at `35bd2f4fb`, 3.45 seconds after the first review and 4.24 seconds after the second review. An intermediate run took 13.14 seconds because a local edit before the first receipt prevented page reuse. The worker now remembers the verified predecessor even in that order. All 100,006 unchanged files, including fixture files, kept their IDs and nanosecond modification times. The staged-byte counter counts payload writes. The metadata counter includes the sealed journal, book, cache and manifest pages at both endpoints. These counters exclude protocol traffic and filesystem overhead. Adding or removing entries can shift more pages than the single in-place edit measured here.

The idle run at `6bab59745` used two active device workers on loopback. One listed ten temporary projects with 100,000 distinct empty files each plus the fixture contents. Measurement began after both workers were connected and the initial scan had finished. Over 600.019 seconds the process used 1.4098 seconds of CPU (0.2350% of one core). Resident memory sampled every ten seconds ranged from 19,776 to 60,832 KiB. Nine scheduled list refreshes ran. The measurement includes both link endpoints, a synthetic gallery list and the samplers. It excludes project creation, initial hashing, cleanup, the desktop window and the half-hour safety scan. A previous run stopped at the disk guard after two minutes and was discarded.

The idle measurement above is historical. The new path also checks the directory creation time, volume UUID and Unity product GUID. It caches the result of cover decoding by file stamp. The earlier synthetic list contained no covers.

The `maximum_project` sandbox at the entry limit ran a real temporary tree through collection and publication, then edited one file and repeated. The first attempt exposed an off-by-one check on excluded items at the limit. The corrected run took 74.13 s and 39.29 s respectively, with 397,656,064 bytes maximum resident size and 316,277,672 bytes peak footprint. This is a scan measurement. It does not bound a full 500,000-file transfer, rollback or a different path length. Large project scans read the previous sealed cache a page at a time and publish manifest pages without cloning the full entry list.

### Review regressions

All 23 assertions in the initial `review` module failed on `8d23cb4ef` with only the test fixtures added. Names below omit the `review::` prefix. The timing test originally sampled an incomplete directory. It now times each gap individually from the first rename returning to the second returning and checks all 1,000 installed files. Two serial debug runs timed 1,000 replacements after approval. One took 1.165 s with a median gap of 0.083 ms, 99th percentile of 0.163 ms and maximum of 0.189 ms. The second took 6.04 s with a median gap of 0.118 ms, 99th percentile of 3.20 ms and maximum of 12.88 ms. An earlier run under concurrent test load saw a maximum of 25.52 ms. These are measurements on one machine, with no bound on scheduler delays. The gate test also failed on that head and now passes without changing the gate test.

Additional checks inject a disk failure after each of six moves, simulate equal vectors with different bytes, exercise all six pair meeting orders on three devices, check that an ordinary manifest read grants no Get receipt, and leave a stand-in batch Unity process running after its interactive editor exits. A failed publication keeps the last revision and retries. The 100,000-file timing column was measured before the last receipt, recovery notice and package mapping changes. The 500,000-entry run preceded the exclusion flags.

| Finding | Failing baseline cases |
|---|---|
| 1 | `r06_one_refused_file_leaves_half` |
| 2 | `r05_ide_save_during_apply`, `r16_apply_time` |
| 3 | `r01_undo_before_receipt`, `r04b_three_undo_echo` |
| 4 | `r03_restored_backup` |
| 5 | `r02_save_again_before_receipt`, `r04_three_false_conflict` |
| 6 | `r09_bring_back_after_an_edit`, `r09b_two_recoveries` |
| 7 | `r15_clock` |
| 8 | `r10_deleted_copy_cannot_be_got_again`, `r10b_original_lost` |
| 9 | `r17_volume_number_changed` (simulated) |
| 10 | `r07_ds_store` |
| 11 | `r12_git_package_and_unitys_lock`, `r18_overridden_registry_package` |
| 12 | `r12b_cache_edit` |
| 13 | `r08_removed_folder_holding_git` |
| 14 | `r13_bom_in_package_json` |
| 15 | `r11_partial_removed` |
| 16 | `r19_same_stamp` |
| 17 | `r14_peer_replaces_a_project_never_shared` |

### Second review regressions

The second review fixtures ran on the pre-fix tree (now `5eb006bbc`) with test-only kill hooks. There were 23 failures, three passing controls and one ignored randomized test. The short names below identify tests in `review::second`. Each row includes a failing baseline case. The controls `q06`, `q15` and `q22` already passed. The two-project control also checks that the other project finishes while its neighbour is locked.

| Finding | Baseline failure | Verification |
|---|---|---|
| 1 | q05, q05b | Restore question survives edits while the other Unity is open |
| 2 | q06b | Deleting and immediately getting again cannot erase work seen only by a third device |
| 3 | q01 | Finder data leaves with a deleted folder |
| 4 | q02, q21 | Directory reuse, case rename and excluded children |
| 5 | q08 | Game starts during restoration, then automatic retry |
| 6 | q07 | A pending journal stays listed |
| 7 | q10, q11, q20 | Deduplicated conflict projects and a concurrent save |
| 8 | q03 | Equal edits join histories |
| 9 | q13 | Simulated device-number change for backups, jobs and partials |
| 10 | q16 | Project renamed during recovery |
| 11 | q09 | Embedded package count and split removals cannot hide large changes |
| 12 | q04, k_kept_up_to_date_on_both | Undo and equal package documents keep history without empty backups |
| 13 | q14b | Changed file number cannot cause retained data to be discarded |
| 14 | q12 | Follow another group member after the initial source disappears |
| 15 | q17 | Work after the final move survives restart |
| 16 | q19, k_three_kept | Reverted package edits clear stale conflicts and equal copies converge |
| Packages | k_plan_folder_travels | Plan staging never travels |

The ignored `review::second::random::random` test prints each seed. Run `RT_SEED=70101 RT_N=300 RT_DEV=0 RT_JOBS=6 RT_FINDER=1 RT_HARD=1 python3 scripts/project-sync-bench.py <binary> random` with the test executable above. Device count cycles through two, three and four. Even seeds use serial edits, odd seeds allow concurrent edits. Each case makes 160 random choices before checking the edit history, choosing a conflict winner if needed, restoring a backup, answering the restore question, deleting a copy and getting it again. The kill hook unwinds at a journal move and reopens the persisted state. Separate child-process tests exit at each move. Neither test simulates a hardware power cut.

Two sandbox runs of seeds 70101 through 70400 each passed all 300 rounds, with the same counts below. The second run at `e526515e5` took 962.57 s and peaked at 58,490,880 resident bytes. The counts cover 48,000 choices per run. A new value is a distinct token generated for a write or creation. The oracle checks surviving edits, convergence after decisions, completion of recovery and resumed following. No edits were lost or copies left waiting without a question in these runs.

| Devices | Seeds | New values | Interrupted moves | Conflict choices |
|---|---:|---:|---:|---:|
| 2 | 100 | 3,473 | 116 | 50 |
| 3 | 100 | 3,536 | 155 | 50 |
| 4 | 100 | 3,843 | 220 | 50 |

The first run also counted 14 untracked private directories in 13 temporary fixtures before cleanup. Three directories remained on the second run, on seeds 70219 and 70397. A stale plan could create an empty retention folder before discovering that an old file had disappeared. `stale_plan_removes_only_the_empty_retention_folder` failed with two folders where only staging should remain. The planner now removes unused slots and generated manifests on error, retaining anything else. Each of the 13 affected seeds and 70013 passed again with zero untracked directories. The random test now fails on an untracked directory. These were targeted reruns after the cleanup fix.

`deferred_replay_after_play_without_a_verification_lease` initially left a scene missing when startup recovery found the worker lock held and that worker lacked a current lease. The worker now also performs local replay after play ends with an expired lease. This test, the stale plan regression and all 79 other ordinary tests outside the timing run passed. The project lock, stand-in editor and Unity gate tests passed. Desktop checks passed on macOS and for Windows GNU. The separate package updater process and window were outside this test.

An earlier run during concurrent tests missed the 50 ms target for the longest gap in 1,000 replacements. It took 11.58 s, with median 0.670 ms, 99th percentile 15.91 ms and maximum 53.41 ms. The separate run at `76c9a63d3` passed in 0.987 s with median 0.082 ms, 99th percentile 0.125 ms and maximum 0.144 ms. These measurements include scheduler pauses. The idle and 500,000-entry measurements above predate this review.

### Third review regressions

The third review used temporary projects on direct loopback links. On `1bea1e063` the 15 cases below with a `t` number failed. The two controls `t03b` and `t16` passed. A separate forced-card test also failed on that tree, as did the portable setup inventory check. The Windows lock test needs Windows to exercise the leftover file. The Unix test checks the live and released directory handle.

| Item | Regression | Expected result |
|---|---|---|
| A1 | t01, t01b, t12, t15, `all_four_answers_exclude_unseen_work` | No answer claims a save known only by its listing |
| A2 | t17 | A computer that never met the rescued project cannot receive it |
| B1 | t09 | Opening an empty folder in Finder leaves the revision unchanged |
| B2 | t05 | Repeated saves reuse an untouched sibling |
| B3 | t02, t06, t14 | A cancelled or waiting download leaves other pairs active |
| B4 | t04 | A failed match returns to Available |
| B5 | t03 | Rescue clears recovery on all pairs |
| B6 | t13 | A second press makes no second recovery |
| B7 | `a_closed_lock_is_reusable_and_a_live_one_is_exclusive` | Lock lifetime follows the open handle |
| B8 | t07 | Thirty saves of a scene count once |
| B9 | t08 | An intervening save reopens the conflict |
| C | `stop_waiting_for_a_project_not_here`, `stop_waiting_for_a_busy_or_changing_source`, `embedded_choice_preserves_checkout` | Requested errors can be stopped and the package owner is identified |
| Retention | `decision_work_survives_expiry_after_more_changes`, `calendar_rejects_a_transient_clock_jump`, `short_daily_sessions_credit_time_between_visits` | Newest and decision sets survive expiry |
| Window | `approval_counts_each_area_and_distinct_file`, `bring_back_progress_ignores_a_reentrant_press_and_dismiss_keeps_files`, `ending_a_restore_choice_cannot_turn_a_later_save_into_a_predecessor` | Split counts, progress, dismissal and restore attribution |
| Setup | `project_sync_removes_only_its_own_records` | The inventory includes updater records and excludes project folders |

The first run of the 910001 range exposed two further failures at seeds 910073 and 910151. Two peers referred to a single folder and a refresh changed the revision under the other question. `shared_conflict_splits_when_one_of_two_peers_keeps_editing` and `shared_copies_can_join_and_split_repeatedly_without_piling_up` reproduced the problem and repeated convergence. Additional failing cases covered a rescued folder with changed settings, editing a third sibling before answering, an outdated restore answer and cancelling a restore while work was still happening.

The final sandbox campaigns used the same debug test executable from `7f85e735e` with `RT_DEV=0 RT_JOBS=8 RT_FINDER=1 RT_HARD=1 RT_N=240`. Each range contained every seed exactly once, with 80 runs each on two, three and four computers. All 480 runs passed. The oracle reported no lost edits and no untracked private directories. The table counts generated write and creation values, simulated interruptions at a move and conflict choices. The first run overlapped other tests. The peak covers all eight concurrent workers in the test process.

| Seeds | Values | Interrupted moves | Conflict choices | Elapsed | Peak resident bytes |
|---|---:|---:|---:|---:|---:|
| 910001–910240 | 8,929 | 462 | 120 | 819.77 s | 68,108,288 |
| 950001–950240 | 8,975 | 521 | 118 | 460.56 s | 69,402,624 |

The ordinary suite passed all 115 tests including the 1,000-file timing assertion. Five tests are opt-in. The randomized test ran separately above. The large-project and idle numbers earlier in this document predate this review.

## Security

- A stolen Orbiters sign-in for an allowed account can enroll a fresh device without a second check.
- That device can read synchronized records and request thumbnails, originals and captures from reachable members.
- It may also receive a valid VRChat session, which can act as that VRChat account.
- The backend sees membership, public keys, timing, sizes and encrypted mailbox metadata. It has no content keys. An actively malicious server could authorize an impostor.
- Removal stops future access for that key. Revoke compromised Orbiters credentials and end shared VRChat sessions separately. Copies already received cannot be recalled.

## Local verification

Use isolated test roots and stand-in accounts only. Build `cargo build -p orbiters-devices-peer` and run `python3 crates/orbiters-devices-peer/check.py ../server-b1222-auto target/debug/n4n0-devices-peer` with Node 22 and the server's backend dependencies available. The script starts the real Express device router with an in-memory store, a single listed fixture member and two processes with separate file keystores. It runs the app thumbnail code on a PNG, a generated capture bundle and the two-second MP4 fixture. It compares original bytes, exercises records in both directions, checks an offline deletion through a restart, removes one peer and checks it stays out. The script closes only the processes it started.

From the server worktree's backend directory run `node --test test/n4n0Devices{Routes,Sweep,Vectors}.test.js`. The route tests cover concurrent starts, recovery, removal through the last device leaving, the private allowlist and older protocol requests. The route tests use a memory store. The tests use no production account or real VRChat session.

For the database run, use `crates/orbiters-devices-peer/check-postgres.sh ../server-b1222-auto target/debug/n4n0-devices-peer` from the app worktree. Docker runs PostgreSQL 17 on a random loopback port with temporary storage. The test router uses the server's Sequelize models and transaction code with one stand-in user. The script stops only its own container.

### Second review

After merging nightly.43, all 22 reproduced regressions passed on the fixed code. See the [second review log](devices-sync/review-2.md) for individual failures, measurements, tests that already passed and the PostgreSQL 17 run. Two local processes verified automatic joining, media thumbnails and bytes, two-way record sync, restoration and removal. A separate direct-link test copied 33,000 stays in one turn, crossing the previous 32,768-row limit. This review changed the app repository only.

Development runs passed 105 focused core tests, 184 focused desktop tests, 27 records tests, 55 pictures tests, 37 sync tests, 32 link tests, 22 language checks and 30 server checks. The native macOS workspace check with all targets and the Windows GNU desktop test compilation both passed. The separate Windows Git Bash script stopped at `pwd -W` on macOS. The full desktop suite is reserved for integration. Real Windows-to-Mac networking, signed keychain access, real VRChat sign-in and the owner's actual library remain untested.

### Review after merging nightly.40

The [before and after log](devices-sync/review.md) includes the observed failures on the pre-fix code. Two stand-in processes on this Mac passed the extended scenario with both the in-memory service and PostgreSQL 17. After the other machine received 500 recorder sessions, the test stopped the sender, restored an older database, dropped its insert trigger and added five visits. On restart all five arrived, the restored machine recovered all 500 sessions, both original backups passed SQLite's check, and the offline deletion arrived. Removal prevented automatic rejoining. This review changed only the app repository.

Separate tests cover VRCX and VRCNext mirroring in both directions, a missing or altered trigger, a restore whose sequence has already overtaken the old cursor, delayed video hashing, cancellation and opening with room for one copy. The recording limits use size-boundary tests. The transferred MP4 was a small fixture. These are development results on synthetic data.

The native macOS workspace check, Windows GNU desktop test compilation, all 22 i18n checks and 30 server tests passed. The Windows Git Bash script `scripts/linux/check.sh mac` cannot run natively on macOS because it uses `pwd -W`. The two macOS folder-watch cases failed in the full run and passed on focused reruns. The core log check still reports seven unbound fields in `orbiters-video/src/edit.rs`, `controller/video_cacher.rs` and `pages/capture_background.rs`. The xtask test `every_program_gives_the_release_version_at_start` expects the version call first. Nightly.40 already calls `start_trace::stage("main")` first. The three logged source files, desktop entry point and xtask test source have no diff against `dd1f9e81f`.

The six-thread desktop suite ran for 927 seconds before the final gallery badge adjustment. It reported 3,903 passed, 75 ignored and six failures. The stand-in launcher passed separately without the setup sandbox variable, and the picture cache case passed on rerun. The four remaining checks point to unchanged nightly.40 files. The layer inventory and engine log readers both name `vr_tool_uninstall.rs`. VRChat state ownership names `controller/launcher/sync.rs:619`. Destructive buttons names `pages/launcher/vr_start.rs:1046`. Both `unseen` checks passed. The desktop dashboard scene walk passed.

The first row-layout screenshot revealed that the destination appeared only on grid cards. The final screenshots show it on the video badges. Hovering shows the full text on narrow cards. The last focused desktop run passed 26 tests. Its simulated computers used separate account history folders. A startup error reproduced in three consecutive runs before the SQLite catalog fix and disappeared in all three reruns. All 12 record tests and 53 picture tests passed. The PostgreSQL and in-memory runs were repeated after the catalog fix. The full desktop suite was not repeated after those final changes.

### Initial results on 2026-12-22 at `d2382c0ba`

Two local peer processes on macOS passed both the in-memory and PostgreSQL runs in allow mode. Each time they established the direct link, listed all three items, verified three thumbnails and compared the downloaded files byte for byte. They merged a video play and a friend's session in opposite directions and kept one copy of a visit recorded by both. After one process stopped, the other could still read the index and the play. A deletion during that interval reached the restarted process. After removal it reported Removed and stayed out. This used synthetic data on one Mac. Playback, cancellation, a signed app's keystore, a real VRChat session and a physical Windows-to-Mac connection were outside this process test.

The server's 30 route, sweep and vector tests passed. A separate desktop run passed 156 device, settings, gallery and architecture tests with six threads. The gallery tests covered opening, cancelling and reopening an MP4 tile. The stand-in VRChat tests included automatic recovery and a deliberate sign-out with sync off. The initial full desktop run had six failures. Five passed in the focused run after fixes, including Settings search and the old manual pairing fixtures. The remaining macOS launcher test passed separately with the fake machine and temporary home, without the setup sandbox variable which bypasses that code. The core logging test `every_value_of_a_log_line_is_given_to_the_macro` found seven unbound fields across three untouched files. Running the same source check against an archive of starting commit `06a5d65cf` produced the same seven fields.

Results before the fixes, abbreviated from the local test logs, are below. Missing Rust APIs produced compiler errors before those tests could run.

| Check | First failing result |
|---|---|
| `devices_automatic_until_explicitly_disabled` | `Settings::default().devices.sync` was false |
| `the_device_switch_survives_disk_reload_and_a_malformed_choice_fails_closed` | `!read.devices.sync` failed with a malformed preference |
| Automatic start and recovery | No `automatic` method. The server refused the empty-code start. A returning member also lost the pending outbox item. |
| Removal followed by the last member leaving | `revoked` was undefined |
| Private rollout | Old client received 200 instead of 404. Stand-in event stream later received 404 instead of 200 without its protocol header. |
| Unlisted app | `the_card_is_invisible_to_unlisted_members_even_with_default_sync` failed |
| VRChat | `automatic_devices_restore_the_same_account_without_a_question` and `signing_out_with_sync_off_still_blocks_automatic_restore` failed |
| Gallery | The scan failed the assertion “the device index includes the video”. A remote MP4 also offered the photo-only Share action. |
| Records | Missing store and library APIs, then the list of retryable reads omitted `history.changes` |
| Search | The registry still named the seven retired add, comparison and start-over actions |

The native macOS workspace check and Windows GNU desktop test compilation passed. The i18n tests passed for all five languages. The separate `scripts/linux/check.sh mac` needs the Windows Git Bash harness and failed here at `pwd -W`. No release build or GPU benchmark ran.

### December 23 connection and gallery checks

Sandbox on one Mac using the local PostgreSQL 17 router, two test processes and disposable accounts. The timer starts at the peer’s link-start event after membership and ends at its first observed direct status. Polling for the status can add time. The joining laptop took 1.555 s on IPv4 loopback only and 1.805 s with both address families enabled. The first member started before the other joined and observed the connection after 13.100 s and 13.084 s respectively. The rebuilt peer repeated the IPv4 measurement in 1.715 s for the joining device and 12.894 s for the first member. Repeat the IPv4 run with `N4N0_TEST_IPV4_ONLY=1` before the PostgreSQL command above. Both runs verified thumbnails and bytes for PNG, 3D capture and MP4, records both ways, an offline deletion, recovery of 500 sessions after restore and removal that survived another poll.

| Before the change | Observed failure |
|---|---|
| `an_address_arriving_after_the_first_miss_needs_no_more_server_turns` | No connection within ten seconds of supplying the address |
| `a_roster_verified_before_the_holder_started_authorizes_only_the_remainder` | The unexpired lease was refused |
| `an_unready_holder_never_reports_a_missing_file` | `Err(NotFound)` for a file still held |
| `the_holder_going_offline_mid_transfer_then_back_resumes_it` | Timed out waiting for Keep after a 120-second wait |
| `first_inventory_is_sent_in_bounded_turns_without_losing_writes` | More than six operations sent at once |
| `recent_history_uses_the_same_relative_time_as_other_pages` | A just-completed sync showed a UTC timestamp |

[Gallery counts and video duration](devices-sync/gallery-devices-grid.jpg), [opened picture](devices-sync/gallery-devices-open.jpg), [recording title](devices-sync/gallery-devices-movie.jpg) and [My devices](devices-sync/devices-network.jpg) use generated fixtures. The permission test checks denial classification, the working-path exception and a loopback probe. A real macOS privacy refusal and physical Windows-to-Mac networking were not exercised in this check. These measurements do not establish the delay on a home network.

The final native workspace check with all targets and Windows GNU desktop test compilation passed. The focused desktop run passed 162 tests. Two unrelated hardware checks were ignored. The language suite passed 22 checks, pictures 59, link 32, records 27, sync 37 and the server 30. The records test requiring real history was left ignored. No full desktop suite or release build ran here.

### Debug screenshots

The macOS window rendered synthetic accounts, device names, transfers and media. These are development screenshots.

- Settings → Accounts shows [no device controls](devices-sync/devices-not-offered.jpg) for an unlisted account. For a listed account see [sync off](devices-sync/devices-off.jpg), [waiting to join](devices-sync/devices-join.jpg), [a member](devices-sync/devices-member.jpg), [history status and the VRCX note](devices-sync/devices-links.jpg), [the removal confirmation](devices-sync/devices-remove.jpg), [Stop sharing sign-in](devices-sync/devices-vrchat-ask.jpg) and [full media copy](devices-sync/devices-keep-copies.jpg).
- Photos & captures shows the [rows](devices-sync/gallery-devices.jpg) and [grid](devices-sync/gallery-devices-grid.jpg) with the video transfer and offline 3D capture. [Temporary and kept videos](devices-sync/gallery-devices-videos.jpg) show the two destinations.
- [History](devices-sync/history-peer.jpg) shows two recorder reports of one visit as a single stay with its video.
- Social shows [two evenings in the same instance](devices-sync/launcher-social-instances.jpg) and [the videos played together](devices-sync/launcher-social-together.jpg) from the saved account with no recorder installed.
