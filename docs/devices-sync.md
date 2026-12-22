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

A positive offer and an Orbiters sign-in enable sync by default. The old settings file wrote a disabled flag even where the person never had the option. The new `devices.automatic_sync` preference ignores that legacy flag. Turning off **Use my devices together** persists across starts. A settings read failure leaves sync off. The optional full local media copy and dismissal at VRChat remain separate choices.

The first device signs its initial log entry and seals the first key to itself. Two concurrent starts serialize under the member row lock. The losing client reads the winning log and asks to join. Existing members process requests automatically using the commitments, opening, transcript, confirmation and signed log entry. A member sees a join notification with the location of Remove. Removal changes the group key, stops the link and blocks that device key from automatic enrollment. Reinstallation with a fresh key counts as a new device.

A server timestamp witnesses initial enrollment, appends and authenticated member log reads. If no member has checked in for 24 hours, a new key may start a fresh log. The server rechecks the deadline under lock. A legacy log gets a grace period from its first read. Old envelopes, pairings and mailbox contents go away. Local data survives. A returning member uses the same key to rejoin and retains queued writes. A revoked key stays excluded. Recovery cannot restore data lost with the last computer.

For VRChat the app asks a directly connected member for the same account after a missing or refused session. With no known account it requires a single unambiguous account advertised by the connected members. A session borrowed from another app is never automatically given away. Sealed grants, version checks, fresh membership checks, final revocation checks and the receiving client's verification still apply. The sign-in card says which device is supplying it. Sign out here blocks another automatic sign-in, even across a sync toggle or a new log, until a deliberate sign-in. The device row can stop sharing sign-in with a particular device.

## Data paths

The existing encrypted mailbox carries device and addressing information, media index counters and the existing small cross-device items. The iroh endpoint runs with relays off. Direct reachability requires an available LAN or other reachable address. Firewalls and NAT can prevent a connection. Media, history and session handovers wait for a direct path.

Photos & captures uses the gallery scan for photos, whole 3D capture bundles and MP4 recordings. It exchanges incremental indexes, gets JPEG thumbnails for visible tiles and fetches the original on click. The tile shows progress and its menu can stop the fetch. Offline devices retain their last known index and cached thumbnails. Previously fetched files remain subject to the existing cache and Keep rules. No personal media bytes, thumbnail or media index crosses the Orbiters backend. The optional full copy still checks free space first.

### History records

The direct-only `history.changes` RPC is limited to 512 KiB per reply. Both peers must be active in the same VRChat account in addition to belonging to the same signed Orbiters roster. Only the local process chooses the SQLite path. Per-key snapshots with a sequence, revision and deletion marker are recorded transactionally in the account's history database. The receiver commits each page with the sender's generation and cursor. A fresh generation starts at the beginning. An imported change is forwarded to other peers, with duplicate versions ignored. Higher revisions win, then deletion, then a deterministic value comparison. Concurrent edits of one row do not retain both variants.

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

### Results on 2026-12-22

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

### Debug screenshots

The macOS window rendered synthetic accounts, device names, transfers and media. These are development screenshots.

- Settings → Accounts shows [no device controls](devices-sync/devices-not-offered.jpg) for an unlisted account. For a listed account see [sync off](devices-sync/devices-off.jpg), [waiting to join](devices-sync/devices-join.jpg), [a member and Remove](devices-sync/devices-member.jpg), [Stop sharing sign-in](devices-sync/devices-vrchat-ask.jpg) and [full media copy](devices-sync/devices-keep-copies.jpg).
- Photos & captures shows the [rows](devices-sync/gallery-devices.jpg) and [grid](devices-sync/gallery-devices-grid.jpg) with the video transfer and offline 3D capture.
