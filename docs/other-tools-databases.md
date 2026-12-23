# Other VRChat tools' databases

While N4N0 is open and VRCX, VRCX-0 or VRCNext is closed, N4N0 writes what the tool missed into the tool's own database (batch 1235).
Settings › Capture & storage › Other VRChat tools: one switch for each tool found, off until turned on. Code: `orbiters_core::other_tools`
(what and how), `orbiters_core::friend_journal` (where the friends' part comes from), `orbiters-desktop/src/controller/other_tools.rs` (when).

What is said here of the tools was read in their public source: VRCX `v2026.11.14` (vrcx-team/VRCX), VRCX-0 `v2.38.0-beta.2` (Map1en/VRCX-0),
VRCNext `2027.0.1` (shinyflvre/VRCNext, `f8cc726`). A version whose tables differ is not written to until it is looked at and added
(`other_tools/{vrcx,vrcx0,vrcnext}.sql` are the tools' own CREATE statements, and what a database is compared with).

## Rules

- **The tool is closed.** Processes are looked at before the database is opened, right before the first statement, every 250 ms of the write and
  before the commit. A tool started meanwhile finds the file as it was. VRCX-0's logger and headless programs count as VRCX-0.
- **All or nothing.** One transaction over one view of the database, SQLite's own lock with 250 ms of patience. If anyone wrote since the view
  was taken, SQLite refuses ours. Nothing of the schema, `user_version`, journal mode or any other setting is changed.
- **Known tables only**: columns, types, NOT NULL, primary key, unique constraints and indexes, CHECK and REFERENCES, triggers (none allowed),
  journal mode WAL, `user_version`, and the tool's own number of its tables' version.
- **Checked and copied first.** `PRAGMA quick_check` before the first write ever; before the first write of each day a copy with SQLite's
  backup (what the write-ahead log holds included), only if its size and 2 GB more are free. The last three are kept in N4N0's local data,
  `other-tools-backups`. While VRChat runs the copy goes a megabyte at a time. "Restore" checks the copy, keeps the present database as
  `…-before-restore.sqlite3`, puts the copy back in one transaction, and turns the switch off.
- **A disk of this computer.** Not on a network drive, not in a folder a cloud or sync program carries.
- **The write-ahead log.** N4N0 does not take the tool's log in when it closes the file. After a write it takes a log of at most 8 MB in (a
  passive checkpoint); a longer one, left by the tool, once a day after the copy.
- **When.** A pass a minute at most, and one when the tool is seen to have closed. A change waits four minutes first: it may still turn out
  otherwise (back online at once). With nothing new here and nothing changed there the database is not opened. Every switch off, or no
  tool found: no thread.
- **Only what N4N0 recorded.** Friends: `friend_events`, written only from the list of the account signed in to N4N0 while it follows VRChat
  (`sessions` and `places` cannot be used: the list they are made from can be a tool's copy). Visits, people, videos: rows whose `source` is
  N4N0. Device sync carries both from the person's other computers. Rows an import brought are never written.
- **From the switch on.** What happened before it was turned on is not written.
- **Where it got to.** For each account and tool: the journal's last row dealt with, the visits dealt with (`other_tools_done`), and the last row
  written. When that row is gone from the tool's database (an older copy put back, a new installation), everything since the switch was
  turned on is looked at again, at most 30 days, and what is there already is found there.
- **While the tool ran** (from 2 minutes after its start to 3 minutes before its end), it wrote for itself: left alone.
- **The same moment twice.** The same value for the same person within 2 minutes is one moment (5 minutes after, for going offline, which
  the tools write late). Two people-made changes there and back differ in what is between them and stay.

## VRCX and VRCX-0

Times: `2026-12-23T18:04:05.123Z` (JavaScript's `toISOString`). Lengths in milliseconds. Tables of an account begin with its id without `_` and `-`.

| Table | Written | How the tool writes it |
| --- | --- | --- |
| `<u>_feed_online_offline` | friends online and offline; the last place and the time there with Offline | `src/coordinators/friendPresenceCoordinator.js`, `src/services/database/feed.js`; VRCX-0 `crates/persistence/src/feed/write.rs`. Offline is written once it lasted 170 s: ours too. `time` of Online is `''` in VRCX, 0 in VRCX-0 |
| `<u>_feed_gps` | friends' places, the place before and the time there | `src/coordinators/userEventCoordinator.js`; none for the first place after coming online |
| `<u>_feed_status` | status and its text, with those before | the same |
| `<u>_notifications` | invites and invite requests, as expired | `src/services/database/notifications.js`: `INSERT OR IGNORE` by VRChat's id, so one the tool gets later is the same row |
| `gamelog_location`, `gamelog_join_leave`, `gamelog_video_play` | own visits, people there, videos' addresses | `src/services/database/gameLog.js`; VRCX-0 adds `owner_id` (`crates/persistence/src/ownership.rs`) |

No feed table has a unique constraint: the check for the same moment is N4N0's own.

**What the tool writes itself at its start.** VRCX reads VRChat's logs on from its newest game log row (the last by number of six tables,
`getLastDateGameLogDatabase`) if that is under 24 hours old; else it begins at now and what was before is lost to it. So:

- newest row recent and a log of this computer newer than it: nothing is written, VRCX will;
- else whole finished visits are written, oldest first and never older than its newest row. VRCX then reads on from the end of the last one.
  A visit that ends after an unfinished one began waits, or VRCX would step over that one;
- VRCX-0 keeps its place in the log file (`config:vrcx_gamelogreplaycheckpoint`, `crates/application-game/src/game_log/processor.rs`) and goes
  on there however old: with one, only visits no log file of this computer tells (the person's other computers') are written.

`gamelogdisabled` set: no game log is written.

**Not written, and why**

| What | Why |
| --- | --- |
| Bio changes | N4N0 does not record them; the tool compares with its own copy at its start |
| Avatar changes | N4N0 has no avatar name, owner or picture for a friend's change (VRChat's live messages no longer carry them) |
| Friend added, removed, new name, trust rank | the tool compares the friends with `<u>_friend_log_current` at its start and writes these itself |
| Boops, group and other notifications | VRChat gives them again to the tool, in a form (`_notifications_v2`) N4N0 does not keep |
| `<u>_avatar_history`, `_avatar_wear_log` | a running total with nothing that says what was already added |
| `_activity_*_v2` | made by the tool from its feeds. It reads feeds newer than `source_last_created_at` only: rows of ours older than that show in the feed, and in the activity charts once the tool rebuilds them |
| Portals, group names of instances, video titles, own join and leave | N4N0 does not record them |

## VRCNext

Times: `2026-12-23T18:04:05.1230000Z` (.NET "o"). Rows have an id of the tool's; ours are `n4n0_` and a digest of what the row is, so the same
thing is the same row. One database for each account (`VRCNData.db` or the account's own).

| Table | Written | How the tool writes it |
| --- | --- | --- |
| `friend_events` | `friend_online`, `friend_offline`, `friend_gps` (worlds VRChat names, with `left_at`), `friend_status`, `friend_statusdesc`, `friend_added`, `friend_removed` | `main/FriendsController.cs`, `Services/TimelineService.cs`. Offline waits 60 s: ours too |
| `events` | `instance_join` with `left_at`, `first_meet`, `meet_again`, `video_url`, `notification` | `main/InstanceController.cs`, `AuthController.cs`, `NotificationsController.cs` |
| `event_players`, `known_users`, `logged_notifs` | who was there, who is known, which notifications were written | the same |
| `world_tracking`, `user_tracking`, `user_year_tracking` | totals, visits, meetings | `Services/SQLite/SQLite.cs` |

- **`tracked`** says the row has a real start and end (1) or is of before that existed (0). It does not count by itself: the totals are added when
  the tool sees time pass, never from the rows. So a visit of ours adds to them once, in the transaction that adds its row, and a visit whose
  row (ours or the tool's) is there adds nothing.
- At its start VRCNext closes or goes on with every open place and visit, ours too. A finished visit to the very instance one is in now waits,
  as the tool would take it for the present one.
- At its start it writes a status that differs from `user_tracking.last_status`: a status of ours moves that one.
- Invites and requests wait a day: VRCNext shows and writes those VRChat still has at its start, and one marked as written would not be shown.
- First meetings are only told apart once `known_users` is filled; until then people are listed without a meeting.

**Not written, and why**: bio and avatar changes (not recorded by N4N0); a new name (the tool has no event for it); friends seen in the same
place (`friend_event_colocated`, a guess the tool makes from its live list); Photos (the tool finds the files itself); launches of VRChat.

## Trying it on a copy

`cargo run --release -p orbiters-core --example other_tools_check -- <vrcx|vrcx0|vrcnext> <copy> <usr_…>`: only a copy in a folder named
`other-tools-trial`, never one in the tools' real folders. It says which tables are not as known, writes a made-up day, writes again (nothing may
come), and checks the file. Then open the tool on that copy.

Tests: `crates/orbiters-core/src/other_tools/tests/`. Times, a million feed rows on an M-series Mac, debug build: the daily check and copy
0.5 to 5 s; the next passes 4 to 15 ms, with the tool's database held for 0 to 6 ms.
