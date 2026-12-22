# Device review regression log

These are selected lines from local debug runs on macOS with six test threads, synthetic accounts and temporary folders. The baseline uses the sync branch after the nightly.40 merge, before the review fixes. Commit `a81fc150f` adds tests only. Further isolated cases were added to the same checkout without changing its production code. The large-file policy check used the original Open condition extracted from that checkout and the same byte boundary as the desktop test. The additional API tests first failed to compile because the new functions did not exist.

## Before the fixes

```text
red-core
test social::tests::two_computers_alerting_for_one_friend_show_one_entry ... FAILED
test social::tests::continuous_visit_has_one_start_but_a_return_is_a_new_visit ... FAILED
test my_history::tests::overlapping_recordings_a_half_hour_apart_are_one_stay_and_meeting ... ok
test history_store::tests::two_computers_recording_one_session_half_an_hour_apart_count_it_once ... ok
test history_store::tests::repeated_place_observations_do_not_crowd_out_the_previous_place ... FAILED

red-records
test tests::a_single_checked_backup_precedes_the_first_trigger ... FAILED
test tests::a_cursor_beyond_a_restored_database_restarts_at_the_first_page ... FAILED
test tests::restarting_checks_missing_and_replaced_triggers_and_recovers_missed_changes ... FAILED
test tests::a_restored_database_changes_generation_even_if_new_writes_overtake_the_old_cursor ... FAILED
test tests::recorder_mirror_never_erases_other_computers_intervals ... FAILED

red-sync
test unanswered_offers_never_spend_the_budget_for_failed_signatures ... FAILED

red-link
test long_recordings_fit_the_direct_blob_limit ... FAILED

red-xtask
test macos::network_permission_covers_the_other_computers ... FAILED

red-desktop
test controller::devices::tests::the_join_wait_uses_the_stream_instead_of_polling_every_three_seconds ... FAILED
test device_pictures::tests::videos_wait_for_vrchat_even_for_fingerprints_and_gallery_posters ... FAILED
test pages::settings_devices::tests::removal_and_sharing_explain_what_to_do_on_each_machine ... FAILED
test pages::settings_devices::tests::removal_and_sharing_explain_borrowed_sessions ... FAILED
test pages::settings_devices::tests::removal_and_sharing_show_history_results ... FAILED
test controller::vrchat_login::qr_tests::a_sign_out_before_the_offer_creates_no_device_file ... FAILED
test controller::devices::tests::pictures::videos_wait_for_vrchat_without_hiding_photos ... FAILED
test controller::devices::tests::pictures::videos_wait_for_vrchat_or_open_with_space_for_one_copy_in_the_cache ... FAILED
test controller::devices::tests::pictures::shutting_down_does_not_wait_for_enumeration_or_hashing ... FAILED

red-log
test social::tests::old_device_duplicates_are_merged_when_the_log_is_read ... FAILED

red-batch
test tests::an_older_activity_batch_preserves_a_return_already_seen_here ... FAILED

red-oversize
test a_video_larger_than_the_cache_is_still_temporary ... FAILED

red-extra
error[E0432]: unresolved imports `super::cause`, `super::failure`, `super::reply_data`, `super::HistoryState`
error[E0599]: no method named `first` found for struct `hashes::Hashes` in the current scope
error[E0599]: no method named `report` found for struct `Exchange` in the current scope
error[E0599]: no method named `videos` found for struct `hashes::Hashes` in the current scope
error[E0599]: no method named `add_videos` found for struct `index::LocalIndex` in the current scope
error[E0425]: cannot find function `move_video` in this scope

red-pg
RuntimeError: restored database sent five new visits timed out

```

The recorder mirror left 0 of 500 sessions. The checkpoint case that had already overtaken the old cursor delivered 4 of 5 new rows. A continuous visit counted twice. The SQL reader returned starts `[2000, 1000]` instead of `[3, 1]`. The older activity batch omitted the return at 20. Both overlapping-interval tests already passed before any change.

The first gallery screenshot showed that a downloaded video's destination appeared only in Grid. The additional test on that build failed before the row badge fix.

```text
test pages::gallery::devices::tests::a_remote_video_offers_open_and_stop_without_a_picture_share_action ... FAILED
assertion `left == right` failed: the destination must be visible in rows
  left: None
 right: Some("Temporary video in the N4N0 cache")
```

The isolated desktop fixtures also logged a history error on startup. A test with two open connections to the same new file reproduced a stale schema read after the first connection installed the triggers.

```text
test tests::two_connections_opened_before_the_first_sync_both_serve_history ... FAILED
Error: table device_stream already exists
```

## After the fixes

The PostgreSQL 17 run and the in-memory run produced the same results. Both used the real device router in allow mode and two local processes.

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

Selected regression cases from the six-thread runs follow.

```text
test history_store::tests::repeated_place_observations_do_not_crowd_out_the_previous_place ... ok
test history_store::tests::two_computers_recording_one_session_half_an_hour_apart_count_it_once ... ok
test my_history::tests::overlapping_recordings_a_half_hour_apart_are_one_stay_and_meeting ... ok
test social::tests::continuous_visit_has_one_start_but_a_return_is_a_new_visit ... ok
test social::tests::old_device_duplicates_are_merged_when_the_log_is_read ... ok
test social::tests::two_computers_alerting_for_one_friend_show_one_entry ... ok
test long_recordings_fit_the_direct_blob_limit ... ok
test hashes::tests::only_uncached_videos_wait_and_cancellation_does_not_publish_a_partial_id ... ok
test place::tests::a_video_moves_only_after_the_fence_and_never_replaces_a_local_file ... ok
test tests::an_older_activity_batch_preserves_a_return_already_seen_here ... ok
test tests::a_cursor_beyond_a_restored_database_restarts_at_the_first_page ... ok
test tests::refused_pages_are_never_success_and_status_resets_with_the_account ... ok
test tests::a_single_checked_backup_precedes_the_first_trigger ... ok
test tests::restarting_checks_missing_and_replaced_triggers_and_recovers_missed_changes ... ok
test tests::a_restored_database_changes_generation_even_if_new_writes_overtake_the_old_cursor ... ok
test tests::two_connections_opened_before_the_first_sync_both_serve_history ... ok
test tests::recorder_mirror_never_erases_other_computers_intervals ... ok
test unanswered_offers_never_spend_the_budget_for_failed_signatures ... ok
test macos::network_permission_covers_the_other_computers ... ok
test place::tests::paused_cache_cleanup_keeps_the_file_and_its_ledger_entry ... ok
test device_pictures::tests::a_video_larger_than_the_cache_is_still_temporary ... ok
test controller::devices::tests::the_join_wait_uses_the_stream_instead_of_polling_every_three_seconds ... ok
test device_pictures::tests::videos_wait_for_vrchat_even_for_fingerprints_and_gallery_posters ... ok
test pages::gallery::devices::tests::a_remote_video_offers_open_and_stop_without_a_picture_share_action ... ok
test controller::vrchat_login::qr_tests::a_sign_out_before_the_offer_creates_no_device_file ... ok
test pages::settings_devices::tests::removal_and_sharing_explain_what_to_do_on_each_machine ... ok
test pages::settings_devices::tests::removal_and_sharing_show_history_results ... ok
test pages::settings_devices::tests::removal_and_sharing_explain_borrowed_sessions ... ok
test controller::devices::tests::pictures::shutting_down_does_not_wait_for_enumeration_or_hashing ... ok
test controller::devices::tests::pictures::videos_wait_for_vrchat_or_open_with_space_for_one_copy_in_the_cache ... ok
test controller::devices::tests::pictures::videos_wait_for_vrchat_without_hiding_photos ... ok
```
