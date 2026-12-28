# Other VRChat tools' databases

Three things are done with them. **Kept up to date**: while N4N0 is open and VRCX (or a fork of it), VRCX-0, VRCX-0-Nanashi or VRCNext is closed, N4N0
writes what the tool missed into the tool's own database (batch 1235). **Imported**: Home's cards put what these hold into N4N0's own history (batch 1214,
`orbiters_core::history_import`), those of the forks as those of the tools they come from. **Imported only**: six smaller tools are read and never written
(batch 1236, the section at the end).

What follows, up to that section, is about writing.
Settings › Capture & storage › Other VRChat tools: one switch for each tool found, off until turned on. Code: `orbiters_core::other_tools`
(what and how), `orbiters_core::friend_journal` (where the friends' part comes from), `orbiters-desktop/src/controller/other_tools.rs` (when).

What is said here of the tools was read in their public source: VRCX `v2026.11.14` (vrcx-team/VRCX), VRCX-0 `v2.38.0-beta.2` (Map1en/VRCX-0),
VRCNext `2027.0.1` (shinyflvre/VRCNext, `f8cc726`). A version whose tables differ is not written to until it is looked at and added
(`other_tools/{vrcx,vrcx0,vrcx0nanashi,vrcnext}.sql` are the tools' own CREATE statements, and what a database is compared with).

## Rules

- **The tool is closed.** Processes are looked at before the database is opened, right before the first statement, every 250 ms of the write and
  before the commit. A tool started meanwhile finds the file as it was. Names are compared without case: whatever has `vrcx` in its name
  (`VRCX.exe` with its browser parts, and `VRCXF`, `VRCX-Jirai`, `BetterVRCX`, `VRCX-Pro`, `VRCX-Pro.Backend`, which use VRCX's own file), whatever has
  `vrcx-0` (its logger and headless programs too), and `VRCNext…`. VRCNext's second process,
  `--watchdog <pid>`, waits for the program to end and then ends itself, whether that was a normal close, a crash or an update
  (`Services/WatchdogRunner.cs`): one whose watched process is no running VRCNext does not count. Arguments that cannot be read count as running.
- **In nobody's hands.** A name can be anything, so before the database is opened and again right before each write the system is asked who has it, its
  `-wal` or its `-shm` open: Windows' Restart Manager, `proc_listpidspath` on a Mac, `/proc/*/fd` on Linux. Anyone but N4N0: not written, the card says another
  program is using it, and that program's own rows of the time are looked for as the tool's are. No answer: the names decide. On a Mac and Linux a
  program of another user stays unseen.
- **All or nothing, in pieces.** Transactions of about 200 journal rows (100 visits), each over one view of the database, with SQLite's own lock and
  250 ms of patience. If anyone wrote since the view was taken, SQLite refuses ours. One that would hold the lock over 180 ms is taken back and
  made again half as large. Nothing of the schema, `user_version`, journal mode or any other setting is changed.
- **Known tables only**: columns, types, NOT NULL, primary key, unique constraints and indexes, CHECK and REFERENCES, triggers (none allowed but VRCX-0-Nanashi's own),
  journal mode WAL, `user_version`, and the tool's own number of its tables' version. Other tables beside them (VRCX-Jirai has some) do not matter.
- **The file is left as the tool leaves it when it closes**: everything in the database, nothing in the write-ahead log. A full `-wal` beside a
  closed tool's file is read into whatever older copy a person puts there, and damages it. After the writes of a pass the log goes in
  (`wal_checkpoint(TRUNCATE)`). If N4N0 ends between a commit and that, a note says so (`log_left`) and the next pass does it, also when the
  switch was turned off meanwhile (tried once then: the database of a tool that is off is not looked at), after a `quick_check` of file and log
  together; if those do not fit, both are left alone.
- **A long log of the tool's own**, left when it was ended by force: the tool would take it in at its next start. N4N0 does it when it writes
  (never when there is nothing to write). Over 8 MB it goes first without holding anyone up (SQLite's passive checkpoint), given up within
  250 ms when the tool starts; then emptying the log takes a moment. See the times below.
- **Checked first.** `PRAGMA quick_check` before the first write ever. It reads the whole file: at half speed, never beside VRChat (the card says it
  waits), and given up when the tool or VRChat starts. It is noted at once, whatever comes of the write; a damaged database
  (one of 0 bytes is one too) is not read again until its file is another.
- **A full drive**, of the database itself: said as that, and tried again once there is more room, or after ten minutes. Under 16 MB free nothing is begun.
- **Copied first**, with SQLite's backup (what the log holds included), only if its size and 2 GB more are free, in N4N0's local data,
  `other-tools-backups`. The copy from before N4N0 first wrote (`…-first-<day>`) is kept for good. Then one before the first write of each later
  day, the last three kept. Days and times in the names are UTC; a copy dated ahead of now counts as the oldest. While VRChat runs the
  copy goes a megabyte at a time.
- **Restore** offers both: "Before N4N0" and the newest daily one. It checks the copy, keeps the present database as `…-before-restore-<day>-<time>`,
  puts the copy back in one transaction, and turns the switch off. Kept are the last three of these, never without the one just made, and the oldest
  since the switch was last turned on; one goes only once a restore succeeded. A present database SQLite cannot read is kept file by file, with its
  `-wal` and `-shm`, and a new one made from the copy takes its place. So a tool has eight copies at most (first, three days, four replaced), and
  the size the card gives is that of all of them.
- **At uninstall** the copies stay unless "Settings and sign-ins" is chosen, which is off by default: they may be the person's only way back. "Caches" does
  not take them, nor does a quiet uninstall. Where N4N0 got to lies in the account's history and in `other-tools-backups/written.json`; both go
  with "Settings and sign-ins" too.
- **A disk of this computer.** Not on a network drive, not in a folder a cloud or sync program carries. When VRCX's settings name a database that is not
  there now, it is not available: the file at the usual place is never taken for it.
- **When.** A pass a minute at most, and one when the tool is seen to have closed. A change waits four minutes first: it may still turn out
  otherwise (back online at once). With nothing new here and nothing changed there the database is not opened. Every switch off, or no
  tool found: no thread.
- **At a quit** the pass under way hears of it as of the tool's start: what is not committed is taken back, and the quit waits three seconds
  for it at most. Friends' changes not in N4N0's own store yet are written there then, and go to the tool at the next start of N4N0. Not a last write into the
  tool: what happened in the last four minutes has to wait anyway. Lost is only a friend added or removed within two minutes of
  the quit, which N4N0 waits for to be sure.
- **Only what N4N0 recorded.** Friends: `friend_events`, written only from the list of the account signed in to N4N0 while it follows VRChat
  (`sessions` and `places` cannot be used: the list they are made from can be a tool's copy). Visits, people, videos: rows whose `source` is
  N4N0. Device sync carries both from the person's other computers. Rows an import brought are never written, nor is anything of them looked up for a row
  of ours: a world's name comes only from N4N0's own visits (`Job::world_name`), a person's from VRChat's friend list or N4N0's own log.
- **A visit is written once it is over.** One of this computer goes on while VRChat runs or its log is not read to the end, however long the log is
  silent. One of another computer is over 30 minutes after its last sign when a later visit is known, else after a day.
- **From the switch on.** The moment is the setting's, one for every account. Off, or a copy put back: every account starts anew. What happened before is
  not written. A switch without a moment, or with one in the future, counts from when that is seen.
- **A clock that was wrong.** A row dated more than five minutes ahead is stepped over. One case is not covered: a visit dated
  ahead, the app's data lost after it, and the clock that wrong once more. It is then written a second time if it was taken out.
- **Once is for ever.** What N4N0 has written into a tool, found there already, or decided to leave out is never written there again, whatever the file
  looks like later: a person who deletes an entry or puts an older copy back keeps exactly that.
- **Where it got to** is kept in two places. In the account's history: the journal's last row dealt with and the visits dealt with
  (`other_tools_done`), for each tool. And beside the copies, `written.json`: how many writes there were and when the last was. If the history knows of
  fewer (it was lost, or an older one put back), nothing from before that last write is written. If both are gone and the switch has been on for
  over ten minutes, writing starts at now.
- **Ended in the middle.** What a write is about to do is said in the history before it. At the next start, files as they were mean it did not
  happen, and it is made; files that changed mean it is done, for the tool may have been used since.
- **While the tool ran** it wrote for itself: left alone. That is taken from its own rows for this account: from the first to the last of them in that run,
  less 2 minutes at its start and 3 at its end. A run with none (another account, signed out) covers nothing. When exactly it was signed out in
  the middle of a run cannot be known: no tool writes that down (VRCX's `lastUserLoggedIn` is only the last sign-in). So what N4N0
  saw outside those rows is looked for one by one, and written if it is not there. An own visit that began while the tool ran and wrote is the tool's.
- **While VRCNext ran** it is stricter, for its entries can be deleted: a run in which it wrote anything counts from the last look before it to its last
  change, and so does the time N4N0 was closed if the file changed meanwhile. A visit is told by `world_tracking` too, which deleting one leaves.
  The price: VRCNext may lack what friends did in the minutes around its start and end, and what another of the person's computers told of such a time.
- **The same moment twice.** The same value for the same person within 2 minutes is one moment (5 minutes after, for going offline, which
  the tools write late). Two people-made changes there and back differ in what is between them and stay.
- **"Up to date"** is said when nothing waits. Else the card says what does: activity of the last minutes, a visit not surely over, visits
  the tool reads itself, invites of the last day, or a game log the person turned off in the tool.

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

- newest row recent and a log of this computer newer than it: a visit after it that a log here tells is left to VRCX, which will read it;
- every other finished visit is written. One that is to be the newest row gets the next number, and VRCX reads on from its end. That is only one with
  no unfinished visit before it, or VRCX would step over that one;
- a visit older than the newest row, or one no log here tells, gets numbers **under** the tool's (0 and below). With a normal number it would do harm:
  VRCX takes the row with the highest number as where it stopped. From an older one it reads the log again from there: lines the person deleted come back,
  and if it is more than 24 hours old it begins at now, and what happened in between is lost. The lists by date show such a visit in its place; the
  Sessions list, which goes by number, shows it at its end. "Last seen" and the other lists by number do the same: each later visit gets lower
  numbers, so of someone VRCX knows only from such visits it shows the oldest as the last;
- in a table without a row of VRCX's own (it never logged a video, say), a number under its own is the last one all the same. A visit that would put
  such a row after VRCX's newest waits until VRCX is past it;
- VRCX-0 keeps its place in the log file (`config:vrcx_gamelogreplaycheckpoint`, `crates/application-game/src/game_log/processor.rs`) and goes
  on there however old: with one, visits after it that a log here tells are left to it. Its rows then say nothing about where it reads on
  (`resume_from` sets the date it reads from to the place's own), so ours get ordinary numbers: VRCX-0 deletes entries only if their number is above 0
  (`gameLogPersistenceRepository.ts`, `mutations.rs`). How far it has read is its newest row by date within the times this computer's logs
  tell of. A place it cannot read counts as none, for VRCX-0 too.

`gamelogdisabled` set: no game log is written, and the card says so.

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

**Whose a visit is.** VRCX-0 and its fork keep several accounts' game logs in one table, each row with its account's number (`owner_id`), and show an account
its own rows and those with 0, from before they kept it (`owner_id IN (0, …)` in `player_list.rs`, `annual_recap.rs`). N4N0 looks for a visit the same way:
one in the same instance at the same time that is another account's says nothing of this one's, which is written. The tables take a row of one second once,
whoever's it is (`UNIQUE(created_at, location)`, `(created_at, type, display_name)`, `(created_at, video_url)`), and two accounts side by side see the same person
come in the same second. A visit with such a row is written whole a millisecond later within its seconds, N4N0 knowing no more than the second; in
VRCX-0-Nanashi, which keeps seconds, with the `event_discriminator` it gives such a time (`beside_others`).

### VRCX's forks

VRCXF (`b26d6a9`), VRCX-Jirai (`c7eaf00`), BetterVRCX (`4e050a5`) and VRCX-Pro (`0c8b225`) keep VRCX's own file, `VRCX/VRCX.sqlite3`, with VRCX's tables and
statements; their `databaseVersion` is 18, 16, 17 and 18. The file does not say which of them wrote it, and all of them may in turn. So **one file is one
tool**: one switch, one import, one copy. The cards call it by what is installed (`vrchat_accounts::vrcx_called`): Windows' list of installed programs
(`VRCXF`, `VRCX-Jirai`, `BetterVRCX`, `VRCX-Pro`, `VRCX`, as their installers write them), the apps in the Applications folders on a Mac. With several, all names;
with none found (a portable copy), "VRCX". A version of the tables N4N0 does not know is not written to, as with VRCX.

### VRCX-0-Nanashi

`bc1a4b5`, a fork of VRCX-0 with a folder and file of its own, `VRCX-0-Nanashi/VRCX-0-Nanashi.sqlite3`. What differs from VRCX-0:

- times are whole Unix seconds in INTEGER columns (`crates/persistence/src/migrations/epoch_seconds.rs`), written so by N4N0 too. Read through temporary views
  that give them VRCX's form (`vrchat_accounts::readable_times`): nothing in the file changes;
- `event_discriminator` tells rows of one second apart: the SHA-256 of a time that is not a whole second, empty for others (`legacy_event_discriminator`); `user_version` is 2, `databaseVersion` 18;
- triggers raise a revision when a row of the game log is changed or deleted (`migrations/`), and three more, `config_local_change_*`, made when it starts
  (`config/repository.rs` L80-118), note when a setting changed. N4N0 only adds rows and changes no setting. These triggers and no others are allowed. A new file
  has the first and gets the others at its first start, so each may be missing. It has more, for its sync between computers, on tables N4N0 does not write.
  All the statements of VRCX, its forks, VRCX-0 and VRCNext that make something were gone through for the same: none of them makes a trigger;
- the pointer to a moved folder still has VRCX-0's name (`VRCX-0.data-dir.json`), looked for in its own folder. When the folder it names is not there (a drive
  taken out), the tool does not start, and N4N0 finds no database: never the one in the usual place, which is an old one. The same for VRCX-0;
- it shares `vrcx-0-logger` and `vrcx-0-headless` with VRCX-0: while one of them runs, both tools count as running.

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
- A move within one world (another instance) keeps the place, as `OnWsFriendLocation` does. A place that arrives late (another computer's) ends when the
  friend's next one, or their going offline, began. Coming online in a world VRChat names is one row, `friend_online` (`OnWsFriendOnline`), with no
  `friend_gps`. One thing differs: moving to a private place ends the last one, which VRCNext leaves open until it closes.
- At its start VRCNext closes or goes on with every open place and visit, ours too. A finished visit to the very instance one is in now waits,
  as the tool would take it for the present one.
- At its start it writes a status that differs from `user_tracking.last_status`: a status of ours moves that one.
- Invites and requests wait a day: VRCNext shows and writes those VRChat still has at its start, and one marked as written would not be shown.
- First meetings are only told apart once `known_users` is filled; until then people are listed without a meeting.

**Not written, and why**: bio and avatar changes (not recorded by N4N0); a new name (the tool has no event for it); friends seen in the same
place (`friend_event_colocated`, a guess the tool makes from its live list); Photos (the tool finds the files itself); launches of VRChat.

## Trying it on a copy

`cargo run --release -p orbiters-core --example other_tools_check -- <vrcx|vrcx0|vrcx0nanashi|vrcnext> <copy> <usr_…>`: only a copy in a folder named
`other-tools-trial`, never one in the tools' real folders. It says which tables are not as known, writes a made-up day, writes again (nothing may
come), and checks the file. Then open the tool on that copy.

Tests: `crates/orbiters-core/src/other_tools/tests/` (`review.rs` and `second.rs`: what two reviews found, a test for each; `others.rs`: a second program
with the file open).

`random.rs` (ignored, it takes minutes) plays random days: friends, visits, the tool used and ended by force, entries deleted in it, copies put back, N4N0
ended at every step of a write, a wrong clock, the app's data lost. It prints its seed and a reason for everything not written:
`cargo test --release -p orbiters-core --lib -- --ignored --nocapture random_days`. On 2026-12-24, 340 rounds for each tool
(first seed 27001) held. In 60 rounds of ordinary days (seed 1; no deletions, copies put back, wrong clock, lost data or sudden end) VRCX and VRCX-0 missed nothing;
VRCNext missed 295 of 18,205 friends' events and 15 of 1,509 visits, all from around the times it ran or N4N0 was closed.

Known, and left:

- VRCX-0 without a place in the log saved (it saves one when it first reads a log): visits with a number under its own cannot be deleted there,
  it says "deleted" and they are still there. The same goes for those written so before it had one.
- A clock hours wrong. What is noted of when a tool ran is cut back to now once the clock is right. A visit in whose middle it is set right can
  be in VRCNext twice. If Orbiters ended while the clock was ahead, entries deleted in VRCNext before the clock was right and Orbiters back can
  be written again. People of two visits that got the same time can be mixed up.
- Orbiters ended in the middle of a write, and the file changed before it was back in that account (also by N4N0's own write for another account): that one
  piece is taken as written, and may be missing.
- Without device sync the journal keeps a month. Device sync turned on later brings older rows again; those not in the tool then are written.
- A visit left to the tool's own reading of the log waits until the tool has a newer line, if the tool has read past it without writing it.

Times on an M-series Mac with a fast disk, release build, a million rows of friends' places (90 to 240 MB):

| | VRCX | VRCX-0 | VRCNext |
| --- | --- | --- | --- |
| First pass: check, copy, a day's writes | 0.6 s | 1.4 s | 1.5 s |
| Next pass (most of it asks who has the file open) | 12 ms | 12 ms | 12 ms |
| 2,000 moves of 200 friends | 84 ms | 148 ms | 117 ms |
| Longest the lock was held meanwhile | under 1 ms | 3 ms | 1 ms |
| A log of 300 MB the tool left | 0.3 s | 0.3 s | 0.3 s |
| Longest another program's write waited meanwhile | 64 ms | 64 ms | 64 ms |

VRCX-0-Nanashi: 60 random rounds (first seed 41001, `R_ONLY=nanashi`), 13,330 entries written in 784 openings, held.

## Tools that are only imported

Code: `orbiters_core::foreign`. Nothing is ever written to these files. Each tool has a number of its own (`history_store::Source`, 5 to 10), every row it
brings carries it, and an import touches only rows with that number.

| Tool | Read in its source | Where it is | Times | What comes in |
| --- | --- | --- | --- | --- |
| VRCM (vrcmteam/VRCM) | `23c28d3`: `storage/StatisticsArchive.kt` (the export), `schemas/…VrcmDatabase/6.json` (its own) | `VRCM/vrcm.db` in the settings folder; the `.sqlite` export picked | export: VRCX's text; own: Unix ms | friends online and offline, their places; times spent with friends |
| VRCAA (an Android app) | `820cbe1`: `helper/DatabaseHelper.kt`, `manager/FeedManager.kt`, `manager/DatabaseManager.kt` | on a phone: its `vrcaa.db`, picked | **local** clock of the phone, written as seconds | friends online and offline |
| VRChatActivityTools | `96e6474`: `Database/DatabaseContext.cs`, `VRChatActivityLogger.cs` | run from any folder: picked | **local** text | own visits, videos |
| VRCTimeline | `338db69`: `Data/AppDbContext.cs`, `Models/WorldVisit.cs`, `Services/SelfPlayerService.cs` | `VRCTimeline/vrchat_activity.db` in the settings folder | **local** text | own visits, people met, videos |
| VRChat Albums | `eb85c99`: `electron/module/{logInfo,logSync,VRChatPlayerJoinLogModel,VRChatPlayerLeaveLogModel,vrchatWorldJoinLog}` | `vrchat-albums` or `VRChatAlbums`, `db.sqlite` in the settings folder | UTC text | own visits, people met |
| VRC PhotoN | `18b6519`: `crates/core/src/db/schema.rs` | `vrc-photon/library.db` in the local data folder | Unix seconds | own visits, people met |

The settings folder is `%APPDATA%`, `~/Library/Application Support`, `~/.config`. Picked files are known by their tables, never by their names.

**While its tool is running.** A database whose tool has it open with a write-ahead log is read as SQLite means it to be shared: as one more reader. That reader puts its mark
into the shared index beside the file (`-shm`), and while the copy is made the tool goes on writing but cannot make its log shorter. The database and the log are not
changed: nothing is written, nothing is moved from the log into the file. The file is open for the copying only and closed at once when that is through, fails or is
stopped. A database with a log that nobody has open is copied as plain files, and nothing is made beside it.

**An import is one thing that does not change.** The file is copied once, as of one moment and with its write-ahead log, from where it truly is (not from beside a
link), into `imports/` beside the history. Only the copy is read from then on: whose tool it is, whose account, what it brings, whether there is something to ask, and the
import. Its content (SHA-256) is what it is known by; other content is another import, from its beginning.

- Which tool it is of is known before anything is asked, and a question comes only when a yes would bring something in. The yes is of that content: whatever lies
  at the file's place by then, what was asked about is what comes in.
- One that was cut short goes on by itself, from the copy and from the beginning (rows that are there are not written again). When the copy is gone, the card says so
  until a file is picked; a tool's own database is simply offered again.
- The folder has a file in it that says what it is, and only files named exactly as such a copy are ever cleaned out of it: a day old, and none an import goes on with. That
  happens before the free space is asked for (twice the file's size and 1 GB).

**Refused, with the reason said**: not a database; damaged; of no tool known here; another VRChat account's; empty; VRCX's, VRCX-0's or VRCNext's own (these
are read where the tool keeps them); and tools that keep **names without ids** (VRCToolBox, VRChatToolBox, VRC Memory Archive, VRCLogAnalyzer): two people of one
name could not be told apart, and names change.

**Left out of what is taken**

- VRChatActivityTools writes people by name only: its meetings stay out, and the card says how many. It does not write when a visit ended either: its length is
  unknown. So do Albums and Timeline for the people their older logs had no id for.
- VRCTimeline's entries made by hand (`IsManual`).
- VRCAA has the world and no instance: no "seen there" entry is made of it.
- Of status, avatar, bio and name changes only the moment is used: the friend was seen then, and the tool was watching.
- A row with an id, a place or a time that is not one, or dated before VRChat or more than five minutes after now (a clock that was a little wrong).
- What does not say whose it is (below). The card says how much.

**Whose it is.** VRCM writes the account. VRCTimeline, Albums and PhotoN write who was in each visit, the person included, but not which of them kept the file.
So of each visit the account on show has only the time it was there itself, by its own coming and going, and of the others and the videos what lies in that time:
a guest of two minutes gets two minutes of the owner's hour. A visit whose people have ids and the account is not among them is another account's, also when the time of
such a row or of the visit itself, or its place, cannot be read, and stays out;
a file with only such visits is refused.

VRChat Albums notes who came and went, and the worlds beside it: people belong to the world entered last. When a world in the file has no time that can be read, the account's second coming ends
the world before it, and what follows belongs to none until the next one that can be placed.

What says nothing of whose it is stays out: a visit whose people have no ids, a video of no visit, the game log in a VRCM export of two accounts, and all of VRCAA and
VRChatActivityTools. When a file has nothing else, the card asks whether it belongs to the account on show, by name, and only a yes brings it in. That yes
does not help against what the file does say: with a visit of another account in it, or this account among a VRCAA file's friends, it stays out.

A yes holds also when another account comes on show while the import waits its turn. A card or a row acts for the account it was shown for, or not at all.

The account is the one on show when the file window opens. Another one on show when the file is chosen: nothing is imported, and the card asks for it again.

**Times** are what the file says. Somebody who came and went in one second was there 0 seconds; one whose going is not in the file has no known length, and none is made
up. An end before somebody's coming is none (a tool that finds a visit left open by a crash closes it where it began).

Local times are placed by the rules this computer's time zone had on that day, each with its own summer time:

- the hour an autumn night has twice: told from all rows of a visit together, by their order and by when it began; the first one where nothing tells;
- the hour a spring night skips: moved on by an hour;
- made in another zone (a phone on a journey, a computer moved since): these times are off by the difference. Nothing in the file tells.

**What is there already.** A visit the tool brought before, to the same world at a time that meets this one's, in an instance that does not say otherwise, is the same visit: it goes with
its people, videos and "seen there" entries, and the file's takes its place, in one transaction for each visit. So the last import counts, whether it says more or less. One
without a known end never takes the place of one with it, and the same holds for each meeting in it: who has no known leaving in the new file keeps the one that is known, as far
as the visit goes. Where one visit ends as the next begins, that moment is the next one's; a video, which has only its world's name, stays when another visit to a world of
that name was there too. What a file does not speak of stays. The meetings in a VRCM export come with the visit they were in, where the file has it with an end. Friends' times online (VRCM,
VRCAA) are replaced the same way, each person's times as one: first those with a known end take the place of what they meet, then the others are set against what remains.

A visit that is there as it is now is not written again. The same file twice changes nothing, and an import that is gone on with after any of its commits ends with the same rows as one that ran
through: a visit without a known end that a known one stood in the way of is looked at again when all others are in.

**Several computers.** Rows of these tools go to the person's other computers as any other (device sync, under the kinds `other:…`; an Orbiters that is older sets them aside and takes
them in once it is updated). An import replaces also what came from another computer. Two computers that import different copies before they meet both keep theirs: of a
visit that is there twice, everything that is shown or counted (lists, hours in a world, time with somebody, times online) takes the shorter one whose length is
known, never both (`foreign/choice.rs`). The next import on either puts it in order.

Two that begin at the same second are one row. Of two values of the same revision device sync otherwise takes the greater text; for the visits, meetings and own times of these tools
it takes the shorter one whose length is known, in whichever order the two computers meet (`length` in `orbiters-records/src/store.rs`; the friends' own times online keep the
other rule, for there the longer one was read later). What belonged to the longer visit is in the history still. **Of VRChatActivityTools, VRCTimeline, Albums and PhotoN a meeting, a place or a
video that came with a visit counts only where a visit of that tool that counts, to that world, holds it**, and for no longer than the visit; with none left it does not count. (A video has the
world's name only; one without a name is of no visit and counts.) No row says which copy it came from: somebody or a video that only the longer copy has, within the time of the shorter
visit, counts. An older Orbiters that set such rows aside reads its peers once more when it is updated.

**Others who write into the history meanwhile.** Nothing is read from the file or reckoned while the history is held, except who was in the visits of before, when somebody else wrote in the
moment since that was read; after 0.4 seconds it is let go for a tenth of one, long enough
for who waits to get in, between two visits or two times of a friend. One visit is written whole, and goes back at once when the app quits.

**Taking it out again**: "Remove" in the tool's row in Settings, after a question that says how many visits, people and videos go. All rows with the tool's number and
no others, in one transaction; on the other computers too. Home does not offer that tool's database again; the row in Settings does.

**A file from someone else.** The copy is opened read only, with views and triggers of its own never run, `ATTACH` off, no text over 1 MB, all from before the first
query; then `quick_check`. Every value is checked before it is used. Rows that share a number count once (the first), of the people and videos of a visit too. At most
3 million entries, 256 MB of text and 20,000 comings or videos in one visit are taken, else nothing. Copying, checking and looking through may take 20 minutes, asked within every loop,
one visit's and the reckoning of the friends' times included, and all of it ends at once when the app quits.

**Known, and left**

- An import waits when an earlier one of the same tool was cut short and there is no room to finish that: it says how much is needed, and nothing of either is lost.
- **The time zone**: the same file of a tool with local times, imported on two computers in different zones, or on one before and after a move, gives other times for the same
  visits. Those shifted by more than their length are then there twice. "Remove", then one import, puts it right.
- VRC PhotoN keeps one row for each person of a visit: someone who left and came back counts from the first coming to the last going.
- The game log in VRCM's export has only the visits shared with friends; the others are not in the file.
- A tool found here whose file was imported from elsewhere before is not offered on Home until it is a quarter larger; "Import again" in the settings does it at once.
- When one computer has imported a visit twice with different lengths and others have imported it once, the one imported twice counts; an import again, or "Remove", puts it right.
- VRCM's file has friends' times without the visit too, so its meetings count also where no visit is left, and the account's own time online that came with a visit may be longer than the visit
  that counts, when two computers imported different copies.
- An earlier visit that the file now has as two or more: a known leaving in it is kept for the first of them only.
- A visit removed by an import on one computer and changed on another before they meet: the later of the two counts, as everywhere in device sync.

Tests: `foreign/tests.rs`, from each tool's own CREATE statements, and `orbiters-records/src/tests.rs` for two computers (both orders, a third import, the removal).

**Left out**: VRC Friend Connect.

## Friends in common: what the friends' graph takes over

`orbiters_core::friend_graph::theirs`, read only, at the graph's opening and whenever a file changed. It is no part of the import above and needs none.

| | Where | Since | Time |
|---|---|---|---|
| VRCX (`d3a4de58`) | `{u}_mutual_graph_friends`, `_links` | 2025-11 | none of their own |
| | `{u}_mutual_graph_meta` (`last_fetched_at`, `opted_out`) | 2026-03 | ISO in UTC |
| VRCX-0 (`849bd34`) and its fork | the same three, `_meta` with `total_count` more | | ISO in UTC |
| VRCNext (`f8cc726`) | `user_tracking.mutuals`, `mutuals_cached_at`, in the account's database | 2026-05 | ISO in UTC |
| | `Caches/mutual_cache.json` (UTF-8 with a byte order mark), one for all accounts | 2026-03 | none |

- **Who was read** is who has a row in `_friends`. A read that failed leaves an old row in `_meta` and none in `_friends`. After a whole fetch every row has the time of its end.
- **`opted_out`** is 1 when VRChat answered 403 or 404. The links of before stay beside it: only the refusal is taken.
- **No date is older than any date.** Such a record is drawn, loses to every dated one and is read again first. That is so for VRCX's links without `_meta` and for all of `mutual_cache.json`, which is written whole after every answer while no entry in it is ever read again: its file's date says nothing of an entry.
- **An empty list** in VRCNext's file proves nothing, since a failed read writes one; nor does one of VRCX's without a date. Both are left out. An empty one with a date in VRCX is "nobody in common".
- **Whose `mutual_cache.json` is** it does not say. The accounts are those in `settings.json`, and those that left a `usr_…_VRCNData.db` or a folder in `Accounts` (VRCNext keeps both when an account is removed). The folders in `Caches/Profiles` are of anybody whose profile was opened and say nothing about it. When VRCNext knows this account and no other, every list that is not empty is its own, short ones and those with former friends too. With others, an entry is taken when three of its people or more are friends of now and at most one in ten, or one alone, is not; its refusals are left out. When VRCNext does not know the account, nothing is taken.
- **Friends of now only.** Whoever is no friend any more goes from the lists, and takes no list along.

To try it on copies: `cargo run --release -p orbiters-core --example friend_graph_check -- <folder> <usr_…>` (what goes where is at its head); it prints how many and how old, nothing else.
