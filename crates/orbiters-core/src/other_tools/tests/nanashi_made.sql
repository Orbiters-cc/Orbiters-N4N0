CREATE TABLE IF NOT EXISTS configs(key TEXT PRIMARY KEY, value TEXT);
CREATE TABLE IF NOT EXISTS config_local_changes (key TEXT PRIMARY KEY, changed_at INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS owners (id INTEGER PRIMARY KEY AUTOINCREMENT, user_id TEXT NOT NULL UNIQUE);
CREATE TRIGGER IF NOT EXISTS config_local_change_insert AFTER INSERT ON configs WHEN substr(lower(NEW.key), 1, 12) = 'config:vrcx_' BEGIN INSERT INTO config_local_changes (key, changed_at) VALUES (NEW.key, CAST(strftime('%s', 'now') AS INTEGER)) ON CONFLICT(key) DO UPDATE SET changed_at = excluded.changed_at; END;
CREATE TRIGGER IF NOT EXISTS config_local_change_update AFTER UPDATE OF value ON configs WHEN substr(lower(NEW.key), 1, 12) = 'config:vrcx_' AND OLD.value IS NOT NEW.value BEGIN INSERT INTO config_local_changes (key, changed_at) VALUES (NEW.key, CAST(strftime('%s', 'now') AS INTEGER)) ON CONFLICT(key) DO UPDATE SET changed_at = excluded.changed_at; END;
CREATE TRIGGER IF NOT EXISTS config_local_change_delete AFTER DELETE ON configs WHEN substr(lower(OLD.key), 1, 12) = 'config:vrcx_' BEGIN INSERT INTO config_local_changes (key, changed_at) VALUES (OLD.key, CAST(strftime('%s', 'now') AS INTEGER)) ON CONFLICT(key) DO UPDATE SET changed_at = excluded.changed_at; END;
CREATE TABLE IF NOT EXISTS {u}_feed_gps (id INTEGER PRIMARY KEY, created_at INTEGER, user_id TEXT, display_name TEXT, location TEXT, world_name TEXT, previous_location TEXT, time INTEGER, group_name TEXT);
CREATE INDEX IF NOT EXISTS {u}_feed_gps_user_created_idx ON {u}_feed_gps (user_id, created_at);
CREATE INDEX IF NOT EXISTS {u}_feed_gps_location_idx ON {u}_feed_gps (location);
CREATE INDEX IF NOT EXISTS {u}_feed_gps_created_id_idx ON {u}_feed_gps (created_at DESC, id DESC);
CREATE TABLE IF NOT EXISTS {u}_feed_status (id INTEGER PRIMARY KEY, created_at INTEGER, user_id TEXT, display_name TEXT, status TEXT, status_description TEXT, previous_status TEXT, previous_status_description TEXT);
CREATE INDEX IF NOT EXISTS {u}_feed_status_user_created_idx ON {u}_feed_status (user_id, created_at);
CREATE INDEX IF NOT EXISTS {u}_feed_status_created_id_idx ON {u}_feed_status (created_at DESC, id DESC);
CREATE TABLE IF NOT EXISTS {u}_feed_bio (id INTEGER PRIMARY KEY, created_at INTEGER, user_id TEXT, display_name TEXT, bio TEXT, previous_bio TEXT);
CREATE INDEX IF NOT EXISTS {u}_feed_bio_user_created_idx ON {u}_feed_bio (user_id, created_at);
CREATE INDEX IF NOT EXISTS {u}_feed_bio_created_id_idx ON {u}_feed_bio (created_at DESC, id DESC);
CREATE TABLE IF NOT EXISTS {u}_feed_avatar (id INTEGER PRIMARY KEY, created_at INTEGER, user_id TEXT, display_name TEXT, owner_id TEXT, avatar_name TEXT, current_avatar_image_url TEXT, current_avatar_thumbnail_image_url TEXT, previous_current_avatar_image_url TEXT, previous_current_avatar_thumbnail_image_url TEXT);
CREATE INDEX IF NOT EXISTS {u}_feed_avatar_user_created_idx ON {u}_feed_avatar (user_id, created_at);
CREATE INDEX IF NOT EXISTS {u}_feed_avatar_created_id_idx ON {u}_feed_avatar (created_at DESC, id DESC);
CREATE TABLE IF NOT EXISTS {u}_feed_online_offline (id INTEGER PRIMARY KEY, created_at INTEGER, user_id TEXT, display_name TEXT, type TEXT, location TEXT, world_name TEXT, time INTEGER, group_name TEXT);
CREATE INDEX IF NOT EXISTS {u}_feed_online_offline_user_created_idx ON {u}_feed_online_offline (user_id, created_at);
CREATE INDEX IF NOT EXISTS {u}_feed_online_offline_created_id_idx ON {u}_feed_online_offline (created_at DESC, id DESC);
CREATE INDEX IF NOT EXISTS {u}_feed_online_offline_online_location_idx ON {u}_feed_online_offline (location) WHERE type = 'Online';
CREATE TABLE IF NOT EXISTS {u}_self_profile_log (id INTEGER PRIMARY KEY AUTOINCREMENT, created_at INTEGER NOT NULL DEFAULT 0, field TEXT NOT NULL DEFAULT '', value TEXT NOT NULL DEFAULT '', previous_value TEXT NOT NULL DEFAULT '');
CREATE INDEX IF NOT EXISTS {u}_self_profile_log_field_created_idx ON {u}_self_profile_log (field, created_at DESC, id DESC);
CREATE TABLE IF NOT EXISTS {u}_friend_log_current (user_id TEXT PRIMARY KEY, display_name TEXT, trust_level TEXT, friend_number INTEGER);
CREATE TABLE IF NOT EXISTS {u}_friend_log_history (id INTEGER PRIMARY KEY, created_at INTEGER, type TEXT, user_id TEXT, display_name TEXT, previous_display_name TEXT, trust_level TEXT, previous_trust_level TEXT, friend_number INTEGER);
CREATE INDEX IF NOT EXISTS {u}_friend_log_history_user_id_idx ON {u}_friend_log_history (user_id);
CREATE INDEX IF NOT EXISTS {u}_friend_log_history_created_idx ON {u}_friend_log_history (COALESCE(created_at, 0) DESC, id DESC);
CREATE TABLE IF NOT EXISTS {u}_notifications (id TEXT PRIMARY KEY, created_at INTEGER, type TEXT, sender_user_id TEXT, sender_username TEXT, receiver_user_id TEXT, message TEXT, world_id TEXT, world_name TEXT, image_url TEXT, invite_message TEXT, request_message TEXT, response_message TEXT, location TEXT, expired INTEGER, seen INTEGER NOT NULL DEFAULT 0);
CREATE INDEX IF NOT EXISTS {u}_notifications_created_id_idx ON {u}_notifications (created_at DESC, id DESC);
CREATE TABLE IF NOT EXISTS {u}_notifications_v2 (id TEXT PRIMARY KEY, created_at INTEGER, updated_at INTEGER, expires_at INTEGER, type TEXT, link TEXT, link_text TEXT, message TEXT, title TEXT, image_url TEXT, seen INTEGER, sender_user_id TEXT, sender_username TEXT, data TEXT, responses TEXT, details TEXT);
CREATE INDEX IF NOT EXISTS {u}_notifications_v2_created_id_idx ON {u}_notifications_v2 (created_at DESC, id DESC);
CREATE INDEX IF NOT EXISTS {u}_notifications_v2_seen_created_id_idx ON {u}_notifications_v2 (seen, created_at DESC, id DESC);
CREATE INDEX IF NOT EXISTS {u}_notifications_v2_type_created_id_idx ON {u}_notifications_v2 (type, created_at DESC, id DESC);
CREATE TABLE IF NOT EXISTS {u}_app_notification_log (id TEXT PRIMARY KEY, created_at INTEGER NOT NULL, type TEXT NOT NULL, subject_id TEXT NOT NULL DEFAULT '', subject_name TEXT NOT NULL DEFAULT '', image_url TEXT NOT NULL DEFAULT '', message_key TEXT NOT NULL, message_params TEXT NOT NULL DEFAULT '{}');
CREATE INDEX IF NOT EXISTS {u}_app_notification_log_created_id_idx ON {u}_app_notification_log (created_at DESC, id DESC);
CREATE TABLE IF NOT EXISTS {u}_avatar_history (avatar_id TEXT PRIMARY KEY, created_at INTEGER, time INTEGER);
CREATE TABLE IF NOT EXISTS {u}_avatar_wear_log (id INTEGER PRIMARY KEY AUTOINCREMENT, avatar_id TEXT NOT NULL, started_at INTEGER NOT NULL, ended_at INTEGER NOT NULL, time INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS {u}_avatar_wear_log_ended_idx ON {u}_avatar_wear_log (ended_at);
CREATE INDEX IF NOT EXISTS {u}_avatar_wear_log_started_idx ON {u}_avatar_wear_log (started_at);
CREATE TABLE IF NOT EXISTS gamelog_location (id INTEGER PRIMARY KEY, created_at INTEGER, event_discriminator TEXT NOT NULL DEFAULT '', location TEXT, world_id TEXT, world_name TEXT, time INTEGER, group_name TEXT, owner_id INTEGER NOT NULL DEFAULT 0, UNIQUE(created_at,location,event_discriminator));
CREATE TABLE IF NOT EXISTS gamelog_join_leave (id INTEGER PRIMARY KEY, created_at INTEGER, event_discriminator TEXT NOT NULL DEFAULT '', type TEXT, display_name TEXT, location TEXT, user_id TEXT, time INTEGER, owner_id INTEGER NOT NULL DEFAULT 0, UNIQUE(created_at,type,display_name,event_discriminator));
CREATE TABLE IF NOT EXISTS gamelog_portal_spawn (id INTEGER PRIMARY KEY, created_at INTEGER, event_discriminator TEXT NOT NULL DEFAULT '', display_name TEXT, location TEXT, user_id TEXT, instance_id TEXT, world_name TEXT, owner_id INTEGER NOT NULL DEFAULT 0, UNIQUE(created_at,display_name,event_discriminator));
CREATE TABLE IF NOT EXISTS gamelog_video_play (id INTEGER PRIMARY KEY, created_at INTEGER, event_discriminator TEXT NOT NULL DEFAULT '', video_url TEXT, video_name TEXT, video_id TEXT, location TEXT, display_name TEXT, user_id TEXT, owner_id INTEGER NOT NULL DEFAULT 0, UNIQUE(created_at,video_url,event_discriminator));
CREATE TABLE IF NOT EXISTS gamelog_resource_load (id INTEGER PRIMARY KEY, created_at INTEGER, event_discriminator TEXT NOT NULL DEFAULT '', resource_url TEXT, resource_type TEXT, location TEXT, owner_id INTEGER NOT NULL DEFAULT 0, UNIQUE(created_at,resource_url,event_discriminator));
CREATE TABLE IF NOT EXISTS gamelog_event (id INTEGER PRIMARY KEY, created_at INTEGER, event_discriminator TEXT NOT NULL DEFAULT '', data TEXT, owner_id INTEGER NOT NULL DEFAULT 0, UNIQUE(created_at,data,event_discriminator));
CREATE TABLE IF NOT EXISTS gamelog_external (id INTEGER PRIMARY KEY, created_at INTEGER, event_discriminator TEXT NOT NULL DEFAULT '', message TEXT, display_name TEXT, user_id TEXT, location TEXT, owner_id INTEGER NOT NULL DEFAULT 0, UNIQUE(created_at,message,event_discriminator));
CREATE TABLE IF NOT EXISTS gamelog_revision
             (id INTEGER PRIMARY KEY CHECK (id = 1), value INTEGER NOT NULL);
INSERT OR IGNORE INTO gamelog_revision (id,value) VALUES(1,0);
CREATE TRIGGER IF NOT EXISTS gamelog_location_revision_update
                     AFTER UPDATE ON gamelog_location
                     BEGIN
                         UPDATE gamelog_revision SET value = value + 1 WHERE id = 1;
                     END;
CREATE TRIGGER IF NOT EXISTS gamelog_location_revision_delete
                     AFTER DELETE ON gamelog_location
                     BEGIN
                         UPDATE gamelog_revision SET value = value + 1 WHERE id = 1;
                     END;
CREATE TRIGGER IF NOT EXISTS gamelog_join_leave_revision_update
                     AFTER UPDATE ON gamelog_join_leave
                     BEGIN
                         UPDATE gamelog_revision SET value = value + 1 WHERE id = 1;
                     END;
CREATE TRIGGER IF NOT EXISTS gamelog_join_leave_revision_delete
                     AFTER DELETE ON gamelog_join_leave
                     BEGIN
                         UPDATE gamelog_revision SET value = value + 1 WHERE id = 1;
                     END;
CREATE TRIGGER IF NOT EXISTS gamelog_video_play_revision_update
                     AFTER UPDATE ON gamelog_video_play
                     BEGIN
                         UPDATE gamelog_revision SET value = value + 1 WHERE id = 1;
                     END;
CREATE TRIGGER IF NOT EXISTS gamelog_video_play_revision_delete
                     AFTER DELETE ON gamelog_video_play
                     BEGIN
                         UPDATE gamelog_revision SET value = value + 1 WHERE id = 1;
                     END;
CREATE TRIGGER IF NOT EXISTS gamelog_portal_spawn_revision_update
                     AFTER UPDATE ON gamelog_portal_spawn
                     BEGIN
                         UPDATE gamelog_revision SET value = value + 1 WHERE id = 1;
                     END;
CREATE TRIGGER IF NOT EXISTS gamelog_portal_spawn_revision_delete
                     AFTER DELETE ON gamelog_portal_spawn
                     BEGIN
                         UPDATE gamelog_revision SET value = value + 1 WHERE id = 1;
                     END;
CREATE TRIGGER IF NOT EXISTS gamelog_resource_load_revision_update
                     AFTER UPDATE ON gamelog_resource_load
                     BEGIN
                         UPDATE gamelog_revision SET value = value + 1 WHERE id = 1;
                     END;
CREATE TRIGGER IF NOT EXISTS gamelog_resource_load_revision_delete
                     AFTER DELETE ON gamelog_resource_load
                     BEGIN
                         UPDATE gamelog_revision SET value = value + 1 WHERE id = 1;
                     END;
INSERT INTO configs VALUES ('config:vrcx_0_databaseversion','18');
PRAGMA user_version=2;