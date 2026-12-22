# Second device review on nightly.43

All runs used development builds on one Mac with stand-in accounts, synthetic data and private temporary folders. The reviewer's tests were applied in `02ceeb8b8`. The comparison used the same nightly.43 merge (`a46539162`) on both sides. For the first run the second review's implementation changes were reversed locally, leaving the first review's fixes in place. The tests called the corresponding old APIs for batching, trimming and page refresh. Test-only observations of the game pause and active transfer made the timing assertions deterministic. The SQLite count assertions use signed 64-bit integers because rusqlite does not read a count into Rust's `usize`.

## Observed before the fixes

| Finding | What failed |
|---|---|
| N1 | No local recorder folders. The assistant got zero parts and History displayed zero of the expected one merged visit. |
| N2 | Two evenings became one. Live input rejected the second sighting. Batch merge and JSON reload each kept only time 1. SQLite returned `[1]` instead of `[86401, 1]`. |
| N3 | The initial scans hashed 1 and 3 items instead of zero. A new picture was indexed during the simulated game. |
| N4 | Cache cleanup discarded both 0.mp4 and 2.mp4. Only 2.mp4 was unprotected. Cancelling an active transfer left partial bytes on disk. |
| N5 | The origin marked two rows as coming from the peer. The corrected session still ended at 900 instead of 500. |
| N6 | The old backup had zero rows when the live file had one before trigger installation. |
| N7 | Both the killed process fixture and the scoped cleanup test left the interrupted backup behind. |
| N8 | Both mixed-version tests stopped with `unknown table`. |
| N9 | The space check accepted seven times the database size plus reserve. The rolling place cache had 90 changes instead of 60. |
| N10 | Reloading settings after an old writer enabled sync again. |
| First copy | One direct-link turn ended at `More` with 32,768 of 33,000 stays. |

Three of the reviewer's records checks already passed before the fixes. Restoring the first backup respected later deletions, a crash between the watermark and commit preserved history, and old application writes were followed. The two measurement tests also ran on both versions. The game yield decision has its own post-fix unit check in addition to the direct-link regression.

## Size and timing in this fixture

On the fixed code the reviewer's 552,673-row sample went from 52 MiB to 210 MiB plus a 158 MiB WAL measured after setup, before checkpointing. Setup with backup took 2.58 seconds. A local page loop copied 1,083 pages in 25.96 seconds. This loop bypasses the network and device scheduling. The 60,000-place sample used about 1,400 bytes per visit, 2.96 seconds for its first publish and 0.89 seconds when unchanged. Times describe this run only. The disk reserve is an estimate. Full SQL history and deletion records can still grow.

## Two processes with PostgreSQL 17

The server worktree was at `22f78bd0`. One allowlisted fixture account used a loopback Express router and a disposable database. Each peer used its own temporary directory and file keystore. The test stopped the sender, restored an earlier database, removed a trigger, recorded new visits and checked the restart. The independent 30 server checks passed, including the 404 and no-storage cases for unlisted members and older protocols.

```text
loopback server ready
both control folders ready
automatic membership and direct link
all three media kinds indexed
verified thumbnail and bytes capture
verified thumbnail and bytes photo.png
verified thumbnail and bytes movie.mp4
history ready Desk
history ready Laptop
records merged both ways
500 recorder sessions received
machine offline
restored database sent five new visits
restored device recovered 500 recorder sessions
both pre-trigger backups verified
reconnected and applied offline deletion
removed device lost membership
removed device stayed out
```

## Before and after test log

The same 22 failing test names matched passing results on the fixed branch. This is the abbreviated comparison of the two test logs.

```text
test an_older_version_rewriting_settings_cannot_reenable_devices ... FAILED  →  ok
test controller::devices::tests::pictures::cancel_discards_the_partial_of_a_running_download ... FAILED  →  ok
test controller::devices::tests::pictures::videos_wait_for_vrchat_without_hiding_photos ... FAILED  →  ok
test hashes::tests::new_capture_batches_keep_their_manifests_and_prior_photos ... FAILED  →  ok
test hashes::tests::uncached_media_waits_and_cancellation_does_not_publish_a_partial_id ... FAILED  →  ok
test history_store::tests::a_long_gap_in_a_persistent_room_is_a_return_in_sql ... FAILED  →  ok
test pages::history::tests::history_shows_peer_recorder_stays_and_videos_without_polluting_the_local_file ... FAILED  →  ok
test place::tests::all_opened_videos_survive_later_downloads_until_restart ... FAILED  →  ok
test social::tests::long_gap_in_a_batch_preserves_both_evenings ... FAILED  →  ok
test social::tests::long_gap_in_an_existing_json_file_survives_reload ... FAILED  →  ok
test social::tests::long_gap_survives_sightings_batches_and_json_reload ... FAILED  →  ok
test social::tests::r2_rows_a_peer_imported_from_vrcx_are_in_my_history ... FAILED  →  ok
test social::tests::r2_two_evenings_in_one_lasting_instance_are_two_visits ... FAILED  →  ok
test tests::a_new_reader_replays_deferred_rows_and_their_deletions ... FAILED  →  ok
test tests::cleanup_only_takes_interrupted_backups_for_this_database ... FAILED  →  ok
test tests::one_turn_crosses_the_old_64_page_limit_over_a_direct_link ... FAILED  →  ok
test tests::only_the_rolling_place_cache_is_bounded_on_both_sides ... FAILED  →  ok
test tests::r2_a_killed_backup_leaves_nothing_behind ... FAILED  →  ok
test tests::r2_a_newer_peer_does_not_stop_the_known_tables ... FAILED  →  ok
test tests::r2_own_mirror_rows_can_still_be_corrected_after_an_echo ... FAILED  →  ok
test tests::r2_the_backup_is_of_the_moment_before_the_first_trigger ... FAILED  →  ok
test tests::room_for_a_copy_alone_is_not_room_for_the_change_log ... FAILED  →  ok
```

## Screen checks

The debug screenshot harness uses private folders. History used `--only history-peer --width 1440 --height 1270` so the earlier visit is visible. The test created one in-memory stay twice, once from VRCX and once from VRCNext, plus a single watched video. The page shows one Starlight Pier stay with High Tide below it.

Social used a saved account in the screenshot fixture. A simulated live account has no verified session, so the app correctly cleared that list. With a saved account, use `--only launcher-social-instances,launcher-social-together --extend 1500 --sequence 1` and inspect the last frame. The first 90 frames can end before the background reader answers. The test used `ORBITERS_HARNESS_FIXTURES` with an isolated account store under `config/social`, the sample user ending in 999 and friend ending in 001. It contained two places and two 30-minute stays at Starlight Pier in instance 4125, one each from VRCX and VRCNext, 24 hours apart. Each stay had a different video two minutes in. There were no local recorder folders. A screenshot caught a footer claiming the history stayed on this computer. The new footer identifies the sources instead.

The gallery used `--only gallery-devices-videos`. The two video badges distinguish the temporary cache from a kept copy. The 3D capture is on an offline device. These screenshots depict stand-in data, with no live VRChat or production connection.
